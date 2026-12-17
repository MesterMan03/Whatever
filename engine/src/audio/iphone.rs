//! A persistent stereo mix feeds the Swift AVAudioSourceNode. Replacing the
//! hardware output after an interruption never discards the game's sinks.
use rodio::{
    Sink,
    dynamic_mixer::{DynamicMixer, DynamicMixerController, mixer},
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU8, Ordering},
};

static OUTPUT: Mutex<Option<DynamicMixer<f32>>> = Mutex::new(None);
// A one-shot diagnostic for device testing. The audio thread never logs,
// allocates for diagnostics or retains any samples.
static SIGNAL: AtomicU8 = AtomicU8::new(0);
const LISTENING: u8 = 1;
const RENDERED: u8 = 2;

pub(super) fn take_signal() -> bool {
    SIGNAL.load(Ordering::Relaxed) == RENDERED && SIGNAL.swap(0, Ordering::Relaxed) == RENDERED
}
pub(super) struct Mixer(Arc<DynamicMixerController<f32>>);
impl Mixer {
    pub fn new() -> anyhow::Result<Self> {
        let (input, output) = mixer(2, 48000);
        #[cfg(target_os = "ios")]
        if whatever_platform::mobile::stats_enabled() {
            SIGNAL.store(LISTENING, Ordering::Relaxed);
        }
        *OUTPUT
            .lock()
            .map_err(|_| anyhow::anyhow!("iPhone audio mixer unavailable"))? = Some(output);
        Ok(Self(input))
    }

    pub fn sink(&self) -> Sink {
        let (sink, source) = Sink::new_idle();
        self.0.add(source);
        sink
    }
}
impl Drop for Mixer {
    fn drop(&mut self) {
        if let Ok(mut output) = OUTPUT.lock() {
            output.take();
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_ios_mix(left: *mut f32, right: *mut f32, count: usize) {
    // SAFETY: AVAudioSourceNode supplies two disjoint non-interleaved planes
    // of exactly count frames. Never wait for simulation startup or shutdown.
    let (left, right) = unsafe {
        (
            std::slice::from_raw_parts_mut(left, count),
            std::slice::from_raw_parts_mut(right, count),
        )
    };
    if let Ok(mut slot) = OUTPUT.try_lock()
        && let Some(mixer) = slot.as_mut()
    {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            *l = mixer.next().unwrap_or_default();
            *r = mixer.next().unwrap_or_default();
        }
        if SIGNAL.load(Ordering::Relaxed) == LISTENING
            && left
                .iter()
                .chain(right.iter())
                .any(|sample| sample.abs() > 0.0001)
        {
            SIGNAL.store(RENDERED, Ordering::Relaxed);
        }
    } else {
        left.fill(0.);
        right.fill(0.);
    }
}

#[test]
fn iphone_audio_drives_both_planes_and_silences_before_boot() -> anyhow::Result<()> {
    let render = || {
        let mut left = [1.; 128];
        let mut right = [1.; 128];
        unsafe { whatever_ios_mix(left.as_mut_ptr(), right.as_mut_ptr(), left.len()) };
        (left, right)
    };
    let silent = ([0.; 128], [0.; 128]);
    SIGNAL.store(LISTENING, Ordering::Relaxed);
    assert_eq!(render(), silent);
    assert!(!take_signal());
    let output = Mixer::new()?;
    let sink = output.sink();
    sink.append(rodio::buffer::SamplesBuffer::new(
        2,
        48000,
        [0.25f32, -0.5].repeat(256),
    ));
    let (left, right) = render();
    assert!(left.contains(&0.25) && right.contains(&-0.5));
    assert!(take_signal());
    assert!(!take_signal());
    drop(output);
    assert_eq!(render(), silent);
    Ok(())
}
