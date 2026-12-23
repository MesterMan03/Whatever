//! Native input. Only the current VM owner can drain its stream. Never put
//! audio into broadcast events, logs, debug snapshots or shared world state.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use rodio::cpal::{
    self, FromSample, SampleFormat, SizedSample,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Default)]
struct Buffer {
    pcm: Vec<u8>,
    failed: bool,
}
impl Buffer {
    fn push<T: SizedSample>(&mut self, data: &[T], channels: usize, rate: u32)
    where
        f32: FromSample<T>,
    {
        if self.failed || self.pcm.len() + data.len() / channels * 2 > rate as usize * 4 {
            self.failed = true;
            return;
        }
        for frame in data.chunks_exact(channels) {
            let mono = frame.iter().map(|&x| x.to_sample::<f32>()).sum::<f32>() / channels as f32;
            self.pcm
                .extend_from_slice(&((mono.clamp(-1., 1.) * 32767.) as i16).to_le_bytes());
        }
    }
}

struct Capture {
    owner: String,
    _stream: cpal::Stream,
    rate: u32,
    data: Arc<Mutex<Buffer>>,
    last: Instant,
}

fn open<T: SizedSample>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    buffer: &Arc<Mutex<Buffer>>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let channels = config.channels as usize;
    let rate = config.sample_rate.0;
    let samples = Arc::clone(buffer);
    let errors = Arc::clone(buffer);
    Ok(device.build_input_stream(
        config,
        move |input: &[T], _| {
            if let Ok(mut b) = samples.lock() {
                b.push(input, channels, rate);
            }
        },
        move |_| {
            if let Ok(mut b) = errors.lock() {
                b.failed = true;
            }
        },
        None,
    )?)
}

impl Capture {
    fn start(owner: &str, name: Option<&str>) -> Result<Self> {
        let host = cpal::default_host();
        let device = match name {
            None => host.default_input_device(),
            Some(name) => host
                .input_devices()?
                .find(|d| d.name().ok().as_deref() == Some(name)),
        }
        .context("microphone unavailable")?;
        let supported = device.default_input_config()?;
        let config = supported.config();
        let rate = config.sample_rate.0;
        ensure!(
            config.channels > 0 && (8000..=384000).contains(&rate),
            "unsupported microphone format"
        );
        let data = Arc::new(Mutex::new(Buffer {
            pcm: Vec::with_capacity(rate as usize * 4),
            failed: false,
        }));
        let stream = match supported.sample_format() {
            SampleFormat::F32 => open::<f32>(&device, &config, &data)?,
            SampleFormat::I16 => open::<i16>(&device, &config, &data)?,
            SampleFormat::U16 => open::<u16>(&device, &config, &data)?,
            SampleFormat::I32 => open::<i32>(&device, &config, &data)?,
            _ => bail!("unsupported microphone sample type"),
        };
        stream.play()?;
        Ok(Self {
            owner: owner.into(),
            _stream: stream,
            rate,
            data,
            last: Instant::now(),
        })
    }
    fn drain(&mut self) -> Result<Value> {
        let mut b = self
            .data
            .lock()
            .map_err(|_| anyhow::anyhow!("microphone buffer unavailable"))?;
        ensure!(!b.failed, "microphone disconnected or input overflow");
        self.last = Instant::now();
        let bytes = STANDARD.encode(&b.pcm);
        b.pcm.clear();
        Ok(json!({"sampleRate":self.rate,"pcm16Base64":bytes}))
    }
}

#[derive(Default)]
pub(super) struct Microphone {
    pub(super) grants: HashSet<String>,
    pub(super) focused: bool,
    capture: Option<Capture>,
}
impl Microphone {
    pub(super) fn focus(&mut self, focused: bool) {
        self.focused = focused;
        if !focused {
            self.capture = None;
        }
    }
    pub(super) fn expire(&mut self) {
        if self
            .capture
            .as_ref()
            .is_some_and(|c| c.last.elapsed() >= Duration::from_secs(2))
        {
            self.capture = None;
        }
    }
    pub(super) fn remove(&mut self, id: &str) {
        self.grants.remove(id);
        if self.capture.as_ref().is_some_and(|c| c.owner == id) {
            self.capture = None;
        }
    }
    pub(super) fn call(&mut self, id: &str, request: &Value) -> Result<Value> {
        let action = request["action"]
            .as_str()
            .context("missing microphone action")?;
        if action == "granted" {
            return Ok(json!(self.grants.contains(id)));
        }
        ensure!(self.grants.contains(id), "microphone permission denied");
        match action {
            "devices" => Ok(json!(
                cpal::default_host()
                    .input_devices()?
                    .filter_map(|d| d.name().ok())
                    .collect::<Vec<_>>()
            )),
            "start" => {
                ensure!(self.focused, "focus the game before recording");
                ensure!(self.capture.is_none(), "microphone busy");
                let name = if request["device"].is_null() {
                    None
                } else {
                    Some(request["device"].as_str().context("invalid input name")?)
                };
                self.capture = Some(Capture::start(id, name)?);
                Ok(Value::Null)
            }
            "read" | "stop" => {
                let capture = self
                    .capture
                    .as_mut()
                    .filter(|c| c.owner == id)
                    .context("no active microphone recording")?;
                let result = capture.drain();
                if action == "stop" || result.is_err() {
                    self.capture = None;
                }
                result
            }
            _ => bail!("unknown microphone action"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caller_identity_cannot_be_supplied_by_a_mod() {
        let mut mic = Microphone::default();
        mic.grants.insert("approved".into());
        for action in ["devices", "start", "read", "stop"] {
            let forged = json!({"action":action,"id":"approved"});
            assert!(mic.call("other", &forged).is_err());
        }
        assert!(mic.call("approved", &json!({"action":"start"})).is_err());
        mic.remove("approved");
        assert_eq!(
            mic.call("approved", &json!({"action":"granted"}))
                .expect("query"),
            false
        );
    }
    #[test]
    fn downmix_and_bound() {
        let mut b = Buffer::default();
        b.push(&[1f32, -1., 1., 1.], 2, 16000);
        assert_eq!(b.pcm, [0, 0, 255, 127]);
        b.push(&vec![0i16; 32000], 1, 16000);
        assert!(b.failed);
    }
}
