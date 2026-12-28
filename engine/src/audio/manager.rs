use super::sequence::{Sequence, SequenceProgram, Transport};
use std::collections::HashMap;
use std::io::Cursor;
use std::sync::Arc;
use std::time::Duration;

#[cfg(target_os = "ios")]
use super::iphone::Mixer as OutputStreamHandle;
use anyhow::anyhow;
use rodio::{Decoder, Sink, Source};
#[cfg(not(target_os = "ios"))]
use rodio::{OutputStream, OutputStreamHandle};

pub use super::types::{AudioMetadata, AudioState, CloseStrategy, LoadOpts};

struct AudioHandle {
    sink: Sink,
    metadata: AudioMetadata,
    data: Vec<u8>,
    sequence: Option<Arc<Transport>>,
    close_strategy: CloseStrategy,
    mod_id: String,
    volume: f32,
    speed: f32,
    is_looping: bool,
}

impl AudioHandle {
    fn position(&self) -> u64 {
        self.sequence.as_ref().map_or_else(
            || self.sink.get_pos().as_millis() as u64,
            |clock| clock.position(),
        )
    }
}

struct PendingSequence {
    request_id: String,
    audio_id: String,
    mod_id: String,
    opts: LoadOpts,
    task: std::thread::JoinHandle<anyhow::Result<Sequence>>,
}
pub(crate) struct SequenceReady {
    pub request_id: String,
    pub audio_id: String,
    pub mod_id: String,
    pub result: anyhow::Result<AudioMetadata>,
}

pub struct AudioManager {
    pending: Vec<PendingSequence>,
    #[cfg(not(target_os = "ios"))]
    _stream: Option<OutputStream>,
    stream_handle: Option<OutputStreamHandle>,
    handles: HashMap<String, AudioHandle>,
}

impl AudioManager {
    pub fn new() -> anyhow::Result<Self> {
        #[cfg(target_os = "ios")]
        let stream_handle = OutputStreamHandle::new()?;
        #[cfg(not(target_os = "ios"))]
        let (_stream, stream_handle) =
            <whatever_platform::NativePlatform as whatever_platform::Platform>::open_audio_output()
                .map_err(|e| anyhow!("audio output init failed: {e}"))?;
        Ok(AudioManager {
            #[cfg(not(target_os = "ios"))]
            _stream: Some(_stream),
            stream_handle: Some(stream_handle),
            handles: HashMap::new(),
            pending: Vec::new(),
        })
    }

    pub(crate) fn voice_sink(&self) -> Option<Sink> {
        let output = self.stream_handle.as_ref()?;
        #[cfg(target_os = "ios")]
        return Some(output.sink());
        #[cfg(not(target_os = "ios"))]
        Sink::try_new(output).ok()
    }

    pub fn headless() -> Self {
        Self {
            #[cfg(not(target_os = "ios"))]
            _stream: None,
            stream_handle: None,
            handles: HashMap::new(),
            pending: Vec::new(),
        }
    }

    pub fn load(
        &mut self,
        audio_id: String,
        mod_id: String,
        data: Vec<u8>,
        opts: LoadOpts,
    ) -> anyhow::Result<AudioMetadata> {
        let source =
            Decoder::new(Cursor::new(data.clone())).map_err(|e| anyhow!("decode error: {e}"))?;
        self.attach(
            audio_id,
            mod_id,
            data,
            opts,
            source.convert_samples::<f32>(),
            None,
        )
    }

    pub(crate) fn queue_sequence(
        &mut self,
        request_id: String,
        audio_id: String,
        mod_id: String,
        program: SequenceProgram,
        vfs: crate::vfs::VfsHandle,
        opts: LoadOpts,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.stream_handle.is_some(),
            "Audio is unavailable in server mode"
        );
        anyhow::ensure!(self.pending.len() < 8, "too many pending audio sequences");
        // Neither VFS reads nor codec work belongs on the simulation or audio thread.
        let (speed, looping) = (opts.speed, opts.loop_);
        let task = std::thread::Builder::new()
            .name("audio-decode".into())
            .spawn(move || {
                Sequence::new(program, speed, looping, |path| {
                    let key = crate::vfs::VfsPath::parse(path)
                        .ok_or_else(|| anyhow!("invalid audio path: {path}"))?;
                    Ok(vfs.read(&key)?)
                })
            })?;
        self.pending.push(PendingSequence {
            request_id,
            audio_id,
            mod_id,
            opts,
            task,
        });
        Ok(())
    }

    pub(crate) fn cancel_sequences(&mut self, owner: &str) {
        self.pending.retain(|p| p.mod_id != owner);
    }

    pub(crate) fn poll_sequences(&mut self) -> Vec<SequenceReady> {
        let mut ready = Vec::new();
        for index in (0..self.pending.len()).rev() {
            if !self.pending[index].task.is_finished() {
                continue;
            }
            let PendingSequence {
                request_id,
                audio_id,
                mod_id,
                opts,
                task,
            } = self.pending.swap_remove(index);
            let result = task
                .join()
                .map_err(|_| anyhow!("audio decode worker failed"))
                .and_then(|r| r)
                .and_then(|source| {
                    let clock = source.transport();
                    self.attach(
                        audio_id.clone(),
                        mod_id.clone(),
                        Vec::new(),
                        opts,
                        source,
                        Some(clock),
                    )
                });
            ready.push(SequenceReady {
                request_id,
                audio_id,
                mod_id,
                result,
            });
        }
        ready
    }

    fn attach<S>(
        &mut self,
        audio_id: String,
        mod_id: String,
        data: Vec<u8>,
        opts: LoadOpts,
        mut source: S,
        sequence: Option<Arc<Transport>>,
    ) -> anyhow::Result<AudioMetadata>
    where
        S: Source<Item = f32> + Send + 'static,
    {
        let output = self
            .stream_handle
            .as_ref()
            .ok_or_else(|| anyhow!("Audio is unavailable in server mode"))?;
        #[cfg(target_os = "ios")]
        let sink = output.sink();
        #[cfg(not(target_os = "ios"))]
        let sink = Sink::try_new(output).map_err(|e| anyhow!("sink create failed: {e}"))?;
        sink.set_volume(opts.volume);

        if !opts.play {
            sink.pause();
        }
        let metadata = AudioMetadata {
            duration_ms: source.total_duration().map(|d| d.as_millis() as u64),
            channels: source.channels(),
            sample_rate: source.sample_rate(),
        };
        if opts.seek_ms != 0 {
            source
                .try_seek(Duration::from_millis(opts.seek_ms))
                .map_err(|e| anyhow!("seek failed: {e}"))?;
        }
        if sequence.is_none() {
            sink.set_speed(opts.speed);
        }
        if opts.loop_ && sequence.is_none() {
            sink.append(source.repeat_infinite());
        } else {
            sink.append(source);
        }
        self.handles.insert(
            audio_id,
            AudioHandle {
                sink,
                metadata: metadata.clone(),
                data,
                sequence,
                close_strategy: opts.close_strategy,
                mod_id,
                volume: opts.volume,
                speed: opts.speed,
                is_looping: opts.loop_,
            },
        );

        Ok(metadata)
    }

    pub fn play(
        &mut self,
        audio_id: &str,
        volume: Option<f32>,
        speed: Option<f32>,
    ) -> anyhow::Result<u64> {
        let handle = self
            .handles
            .get_mut(audio_id)
            .ok_or_else(|| anyhow!("handle not found"))?;
        if let Some(v) = volume {
            handle.sink.set_volume(v);
            handle.volume = v;
        }
        if let Some(s) = speed {
            if let Some(clock) = &handle.sequence {
                clock.speed(s)?;
            } else {
                handle.sink.set_speed(s);
            }
            handle.speed = s;
        }
        handle.sink.play();
        Ok(handle.position())
    }

    pub fn pause(&mut self, audio_id: &str) -> anyhow::Result<u64> {
        let handle = self
            .handles
            .get_mut(audio_id)
            .ok_or_else(|| anyhow!("handle not found"))?;
        handle.sink.pause();
        Ok(handle.position())
    }

    pub fn stop(&mut self, audio_id: &str) {
        if let Some(handle) = self.handles.remove(audio_id) {
            handle.sink.stop();
        }
    }

    pub fn seek_to(&mut self, audio_id: &str, position_ms: u64) -> anyhow::Result<u64> {
        let handle = self
            .handles
            .get_mut(audio_id)
            .ok_or_else(|| anyhow!("handle not found"))?;
        let prev = handle.position();
        handle
            .sink
            .try_seek(Duration::from_millis(position_ms))
            .map_err(|e| anyhow!("seek failed: {e}"))?;
        Ok(prev)
    }

    pub fn seek(&mut self, audio_id: &str, offset_ms: i64) -> anyhow::Result<u64> {
        let handle = self
            .handles
            .get_mut(audio_id)
            .ok_or_else(|| anyhow!("handle not found"))?;
        let current = handle.position() as i64;
        let new_pos = (current + offset_ms).max(0);

        let clamped = if let Some(dur_ms) = handle.metadata.duration_ms {
            if new_pos >= dur_ms as i64 {
                let last = dur_ms.saturating_sub(1);
                handle
                    .sink
                    .try_seek(Duration::from_millis(last))
                    .map_err(|e| anyhow!("seek failed: {e}"))?;
                handle.sink.pause();
                last
            } else {
                handle
                    .sink
                    .try_seek(Duration::from_millis(new_pos as u64))
                    .map_err(|e| anyhow!("seek failed: {e}"))?;
                new_pos as u64
            }
        } else {
            handle
                .sink
                .try_seek(Duration::from_millis(new_pos as u64))
                .map_err(|e| anyhow!("seek failed: {e}"))?;
            new_pos as u64
        };

        Ok(clamped)
    }

    pub fn set_loop(&mut self, audio_id: &str, loop_: bool) -> anyhow::Result<()> {
        let handle = self
            .handles
            .get_mut(audio_id)
            .ok_or_else(|| anyhow!("handle not found"))?;
        if handle.is_looping == loop_ {
            return Ok(());
        }
        if let Some(clock) = &handle.sequence {
            clock.set_loop(loop_);
            handle.is_looping = loop_;
            return Ok(());
        }
        let was_playing = !handle.sink.is_paused();
        handle.sink.clear();

        if loop_ {
            let src = Decoder::new(Cursor::new(handle.data.clone()))
                .map_err(|e| anyhow!("decode error on loop change: {e}"))?;
            handle.sink.append(src.repeat_infinite());
        } else {
            let src = Decoder::new(Cursor::new(handle.data.clone()))
                .map_err(|e| anyhow!("decode error on loop change: {e}"))?;
            handle.sink.append(src);
        }

        if was_playing {
            handle.sink.play();
        } else {
            handle.sink.pause();
        }

        handle.is_looping = loop_;
        Ok(())
    }

    pub fn query(&self, audio_id: &str) -> anyhow::Result<AudioState> {
        let handle = self
            .handles
            .get(audio_id)
            .ok_or_else(|| anyhow!("handle not found"))?;
        Ok(AudioState {
            position_ms: handle.position(),
            volume: handle.volume,
            speed: handle.speed,
            is_playing: !handle.sink.is_paused() && !handle.sink.empty(),
            is_looping: handle.is_looping,
        })
    }

    /// Returns `(mod_id, audio_id)` pairs for auto-close handles that have finished playing.
    pub fn poll_finished(&mut self) -> Vec<(String, String)> {
        #[cfg(target_os = "ios")]
        if super::iphone::take_signal() {
            tracing::info!("iPhone audio: AVAudioSourceNode rendered non-silent stereo PCM");
        }
        let finished: Vec<String> = self
            .handles
            .iter()
            .filter(|(_, h)| h.sink.empty() && h.close_strategy == CloseStrategy::Auto)
            .map(|(id, _)| id.clone())
            .collect();

        finished
            .into_iter()
            .map(|id| {
                let h = self.handles.remove(&id).unwrap();
                (h.mod_id, id)
            })
            .collect()
    }
}
