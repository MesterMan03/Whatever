//! Sample clips scheduled on the output clock.
use anyhow::{Context, Result, ensure};
use rodio::Source;
use serde::Deserialize;
use std::{
    io::Cursor,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::Duration,
};

const HZ: u32 = 48000;
const DT: f32 = 1.0 / HZ as f32;
const VOICES: usize = 192;

#[derive(Default)]
pub struct Transport {
    rate: AtomicU32,
    position: AtomicU32,
    looping: AtomicBool,
}
impl Transport {
    pub fn speed(&self, value: f32) -> Result<()> {
        ensure!(
            (0.125..=4.0).contains(&value),
            "sequence speed must be 0.125 to 4"
        );
        self.rate.store(value.to_bits(), Relaxed);
        Ok(())
    }
    pub fn position(&self) -> u64 {
        self.position.load(Relaxed) as u64
    }
    pub fn set_loop(&self, enabled: bool) {
        self.looping.store(enabled, Relaxed);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceProgram {
    clips: Vec<ClipSpec>,
    events: Vec<Event>,
    duration_ms: u32,
    wet: f32,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClipSpec {
    path: String,
    sustain_ms: Option<[u32; 3]>,
}
// start ms, gate ms, clip index, playback rate, gain, pan, release ms
#[derive(Deserialize)]
struct Event(u32, u32, usize, f32, f32, f32, u32);
struct Clip {
    frames: Vec<[f32; 2]>,
    step: f64,
    repeat: usize,
}
impl Clip {
    fn decode(spec: ClipSpec, data: Vec<u8>, budget: &mut usize) -> Result<Self> {
        let decoder = rodio::Decoder::new(Cursor::new(data)).context("decode audio clip")?;
        let channels = decoder.channels();
        let hz = decoder.sample_rate();
        ensure!(
            (1..=2).contains(&channels) && (8000..=192000).contains(&hz),
            "unsupported clip format"
        );
        let mut samples = decoder.convert_samples::<f32>();
        let mut frames = Vec::new();
        while let Some(left) = samples.next() {
            ensure!(*budget > 0, "sequence exceeds decoded sample budget");
            *budget -= 1;
            let right = if channels == 2 {
                samples.next().context("missing right channel")?
            } else {
                left
            };
            frames.push([left, right]);
        }
        ensure!(frames.len() > 1, "empty audio clip");
        let mut repeat = 0;
        if let Some(times) = spec.sustain_ms {
            let [start, end, fade] =
                times.map(|ms| ((ms as u64 * hz as u64 / 1000).min(u32::MAX as u64)) as usize);
            ensure!(
                end <= frames.len() && start < end && fade > 1 && fade <= (end - start) / 2,
                "invalid sustain region"
            );
            // Bake one equal-power overlap into the loop tail. Start after
            // that overlap on subsequent passes so the attack plays once.
            frames.truncate(end);
            let (head, tail) = frames.split_at_mut(end - fade);
            for (j, (out, input)) in tail.iter_mut().zip(&head[start..]).enumerate() {
                let t = j as f32 / (fade - 1) as f32;
                let (b, a) = (t * std::f32::consts::FRAC_PI_2).sin_cos();
                for (sample, attack) in out.iter_mut().zip(input) {
                    *sample = *sample * a + attack * b;
                }
            }
            repeat = end - start - fade;
            frames.push(frames[end - repeat]);
        } else {
            frames.push([0., 0.]);
        }
        Ok(Self {
            frames,
            step: hz as f64 / HZ as f64,
            repeat,
        })
    }
    fn wrap(&self, phase: &mut f64) -> bool {
        let end = (self.frames.len() - 1) as f64;
        if *phase >= end {
            if self.repeat == 0 {
                return false;
            }
            *phase = end - self.repeat as f64 + (*phase - end) % self.repeat as f64;
        }
        true
    }
}
struct Voice {
    event: usize,
    phase: f64,
    step: f64,
    gain: [f32; 2],
    attack: f32,
    release: f32,
    fade: f32,
}

struct Delay {
    buf: Vec<f32>,
    idx: usize,
    low: f32,
    feedback: f32,
}
impl Delay {
    fn push(&mut self, v: f32) {
        self.buf[self.idx] = v;
        self.idx += 1;
        if self.idx == self.buf.len() {
            self.idx = 0;
        }
        self.low += 0.54 * (self.buf[self.idx] - self.low);
        if self.low.abs() < 1e-20 {
            self.low = 0.;
        }
    }
}
// Short all-pass stages scatter each onset before it enters the late field.
struct Diffuser {
    samples: Vec<f32>,
    head: usize,
}
impl Diffuser {
    fn new(n: usize) -> Self {
        Self {
            samples: vec![0.; n],
            head: 0,
        }
    }
    fn process(&mut self, input: f32) -> f32 {
        let out = self.samples[self.head] - 0.62 * input;
        let out = if out.abs() < 1e-20 { 0. } else { out };
        self.samples[self.head] = input + 0.62 * out;
        self.head += 1;
        if self.head == self.samples.len() {
            self.head = 0;
        }
        out
    }
}
struct Hall {
    lines: [Delay; 8],
    left: [Diffuser; 3],
    right: [Diffuser; 3],
}
impl Hall {
    fn new() -> Self {
        Self {
            left: [167, 307, 443].map(Diffuser::new),
            right: [181, 271, 487].map(Diffuser::new),
            lines: [953, 1327, 1699, 2017, 2381, 2689, 3011, 3469].map(|n| Delay {
                buf: vec![0.; n],
                idx: 0,
                low: 0.,
                // Match low-frequency decay time across different path lengths.
                feedback: 0.001f32.powf(n as f32 * DT / 1.82),
            }),
        }
    }
    fn clear(&mut self) {
        for d in &mut self.lines {
            d.buf.fill(0.);
            d.low = 0.;
        }
        for d in self.left.iter_mut().chain(&mut self.right) {
            d.samples.fill(0.);
        }
    }
    fn process(&mut self, l: f32, r: f32, wet: f32) -> (f32, f32) {
        if wet == 0. {
            return (l, r);
        }
        let mut x = l;
        let mut y = r;
        for d in &mut self.left {
            x = d.process(x);
        }
        for d in &mut self.right {
            y = d.process(y);
        }
        // Householder feedback with orthogonal stereo taps.
        let mut sum = 0.;
        let mut a = 0.;
        let mut b = 0.;
        for (i, d) in self.lines.iter().enumerate() {
            sum += d.low;
            a += if i & 2 == 0 { d.low } else { -d.low };
            b += if i & 4 == 0 { d.low } else { -d.low };
        }
        for (i, d) in self.lines.iter_mut().enumerate() {
            let input = if i & 1 == 0 { x } else { y };
            d.push(
                d.feedback * (d.low - 0.25 * sum)
                    + if matches!(i, 0 | 3 | 5 | 6) {
                        input
                    } else {
                        -input
                    },
            );
        }
        (l + wet * a * 0.205, r + wet * b * 0.205)
    }
}

pub struct Sequence {
    clock: Arc<Transport>,
    events: Vec<Event>,
    clips: Vec<Clip>,
    voices: Vec<Voice>,
    cursor: usize,
    ms: f64,
    end: u32,
    right: Option<f32>,
    wet: f32,
    hall: Hall,
    frame: u32,
    step: f64,
}
impl Sequence {
    pub fn new(
        bank: SequenceProgram,
        speed: f32,
        looping: bool,
        mut read: impl FnMut(&str) -> Result<Vec<u8>>,
    ) -> Result<Self> {
        ensure!(
            (1..=1024).contains(&bank.clips.len())
                && (1..=200000).contains(&bank.events.len())
                && (1..=86_400_000).contains(&bank.duration_ms)
                && (0.0..=1.0).contains(&bank.wet),
            "invalid sequence dimensions"
        );
        for (i, e) in bank.events.iter().enumerate() {
            ensure!(
                (1..=120000).contains(&e.1)
                    && e.0.saturating_add(e.1) <= bank.duration_ms
                    && e.2 < bank.clips.len()
                    && (0.125..=4.).contains(&e.3)
                    && (0.0..=4.).contains(&e.4)
                    && e.5.abs() <= 1.
                    && (1..=5000).contains(&e.6),
                "invalid sequence event {i}"
            );
            ensure!(i == 0 || e.0 >= bank.events[i - 1].0, "unsorted sequence");
            ensure!(
                i < 128 || e.0 - bank.events[i - 128].0 >= 10,
                "too many onsets in 10 ms"
            );
        }
        let clock = Arc::<Transport>::default();
        clock.speed(speed)?;
        clock.set_loop(looping);
        let mut clips = Vec::with_capacity(bank.clips.len());
        let mut budget = 32 * 1024 * 1024;
        for spec in bank.clips {
            let path = spec.path.clone();
            let data = read(&path).with_context(|| format!("read {path}"))?;
            clips.push(
                Clip::decode(spec, data, &mut budget).with_context(|| format!("decode {path}"))?,
            );
        }
        Ok(Self {
            clock,
            events: bank.events,
            clips,
            voices: Vec::with_capacity(VOICES),
            cursor: 0,
            ms: 0.,
            end: bank.duration_ms,
            right: None,
            wet: bank.wet,
            hall: Hall::new(),
            frame: 0,
            step: 0.,
        })
    }
    pub fn transport(&self) -> Arc<Transport> {
        self.clock.clone()
    }
    fn start(&mut self, i: usize, elapsed: f64) {
        let e = &self.events[i];
        let clip = &self.clips[e.2];
        let step = clip.step * e.3 as f64;
        let mut phase = elapsed * step * HZ as f64 / 1000.;
        if !clip.wrap(&mut phase) {
            return;
        }
        if self.voices.len() == VOICES {
            let mut quietest = 0;
            for k in 1..self.voices.len() {
                if self.voices[k].release < self.voices[quietest].release {
                    quietest = k;
                }
            }
            self.voices.swap_remove(quietest);
        }
        self.voices.push(Voice {
            event: i,
            phase,
            step,
            gain: [
                e.4 * (0.5 - 0.5 * e.5).sqrt(),
                e.4 * (0.5 + 0.5 * e.5).sqrt(),
            ],
            attack: 0.,
            release: 1.,
            fade: 1000. * DT / e.6 as f32,
        });
    }
    fn jump(&mut self, ms: u32) {
        self.ms = ms.min(self.end) as f64;
        self.clock.position.store(self.ms as u32, Relaxed);
        self.voices.clear();
        self.hall.clear();
        self.right = None;
        self.frame = 0;
        self.cursor = self.events.partition_point(|e| e.0 < ms);
        let speed = f32::from_bits(self.clock.rate.load(Relaxed)) as f64;
        let from = self
            .events
            .partition_point(|e| e.0 < ms.saturating_sub(120000));
        for i in from..self.cursor {
            let e = &self.events[i];
            if e.0 + e.1 > ms {
                self.start(i, (ms - e.0) as f64 / speed);
            }
        }
    }
    fn mix(&mut self) -> (f32, f32) {
        let ms = self.ms as u32;
        if self.frame.is_multiple_of(32) {
            self.step = f32::from_bits(self.clock.rate.load(Relaxed)) as f64 * 1000. / HZ as f64;
            self.clock.position.store(ms, Relaxed);
        }
        while self.cursor < self.events.len() && self.events[self.cursor].0 <= ms {
            self.start(self.cursor, 0.);
            self.cursor += 1;
        }
        let mut out = [0., 0.];
        self.voices.retain_mut(|v| {
            let e = &self.events[v.event];
            let clip = &self.clips[e.2];
            if ms >= e.0 + e.1 {
                v.release -= v.fade;
                if v.release <= 0. {
                    return false;
                }
            }
            if !clip.wrap(&mut v.phase) {
                return false;
            }
            let j = v.phase as usize;
            let frac = (v.phase - j as f64) as f32;
            v.attack = (v.attack + 0.01).min(1.);
            let env = v.attack * v.release * v.release;
            for (ch, sample) in out.iter_mut().enumerate() {
                let a = clip.frames[j][ch];
                let b = clip.frames[j + 1][ch];
                *sample += (a + frac * (b - a)) * env * v.gain[ch];
            }
            v.phase += v.step;
            true
        });
        self.frame = self.frame.wrapping_add(1);
        self.ms += self.step;
        let (l, r) = self.hall.process(out[0], out[1], self.wet);
        (l.tanh(), r.tanh())
    }
}
impl Iterator for Sequence {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if let Some(r) = self.right.take() {
            return Some(r);
        }
        if self.ms >= self.end as f64 {
            if !self.clock.looping.load(Relaxed) {
                return None;
            }
            self.jump(0);
        }
        let (l, r) = self.mix();
        self.right = Some(r);
        Some(l)
    }
}
impl Source for Sequence {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        2
    }
    fn sample_rate(&self) -> u32 {
        HZ
    }
    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_millis(self.end as u64))
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.jump(pos.as_millis().min(self.end as u128) as u32);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program() -> SequenceProgram {
        SequenceProgram {
            clips: vec![ClipSpec {
                path: "tone.wav".into(),
                sustain_ms: Some([10, 90, 20]),
            }],
            events: vec![Event(0, 1600, 0, 1., 0.4, 0., 20)],
            duration_ms: 2000,
            wet: 0.,
        }
    }
    fn fixture(_: &str) -> Result<Vec<u8>> {
        let mut wav = b"RIFF".to_vec();
        wav.extend(9636u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        for x in [1u16, 1] {
            wav.extend(x.to_le_bytes());
        }
        for x in [48000u32, 96000] {
            wav.extend(x.to_le_bytes());
        }
        for x in [2u16, 16] {
            wav.extend(x.to_le_bytes());
        }
        wav.extend(b"data");
        wav.extend(9600u32.to_le_bytes());
        for i in 0..4800 {
            wav.extend((((i % 120) as i16 - 60) * 400).to_le_bytes());
        }
        Ok(wav)
    }
    #[test]
    fn changing_speed_preserves_clip_pitch_and_sustains_through_seeks() -> Result<()> {
        let mut seq = Sequence::new(program(), 1., false, fixture)?;
        let clock = seq.transport();
        for (rate, position) in [(1., 250), (2., 750), (0.5, 875)] {
            clock.speed(rate)?;
            let samples: Vec<_> = seq.by_ref().take(24000).step_by(2).collect();
            let crossings = samples
                .windows(2)
                .filter(|s| s[0] < 0. && s[1] >= 0.)
                .count();
            assert!(crossings.abs_diff(100) <= 1);
            assert!(clock.position().abs_diff(position) <= 2);
        }
        seq.try_seek(Duration::from_millis(1200))
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        assert!(seq.by_ref().take(4000).any(|s| s.abs() > 0.05));
        seq.jump(1800);
        assert!(seq.by_ref().take(2000).all(|s| s == 0.));
        seq.jump(2000);
        assert_eq!(seq.next(), None);
        clock.set_loop(true);
        assert!(seq.next().is_some());
        Ok(())
    }
    #[test]
    fn invalid_ranges_and_clips_are_rejected() {
        let mut bank = program();
        bank.clips[0].sustain_ms = Some([0, 105, 20]);
        assert!(Sequence::new(bank, 1., false, fixture).is_err());
        let mut bank = program();
        bank.events[0].2 = 1;
        assert!(Sequence::new(bank, 1., false, fixture).is_err());
        assert!(Sequence::new(program(), 1., false, |_| Ok(Vec::new())).is_err());
    }
}
