//! A single Steam lobby owns capture, routing and playback. Scripts provide
//! a complete seat snapshot, never encoded audio or a claimed sender identity.
use super::{
    NetworkRegistry,
    steam_peer::Socket,
    voice_wire::{self, Header},
};
use crate::audio::{AudioManager, voice::Speaker};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    thread::JoinHandle,
    time::{Duration, Instant},
};
use whatever_platform::gaming::{SocketPort, socket_api::*};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Seat {
    seat: u8,
    peer: Option<String>,
    position: [f32; 3],
    volume: f32,
    muffled: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scene {
    local: u8,
    seats: Vec<Seat>,
    right: [f32; 3],
    volume: f32,
    near: f32,
    range: f32,
    max_range: f32,
    transmit: bool,
    monitor: bool,
}
impl Scene {
    fn seat(&self, id: u8) -> Option<&Seat> {
        self.seats.iter().find(|s| s.seat == id)
    }
    fn validate(&self) -> Result<()> {
        ensure!(
            self.seats.len() <= 16
                && (0.0..=2.0).contains(&self.volume)
                && (0.01..=650.).contains(&self.max_range)
                && (0.01..=self.max_range).contains(&self.range)
                && (0.0..self.range).contains(&self.near)
                && Vec3::from(self.right).is_finite(),
            "Invalid voice settings"
        );
        for (i, s) in self.seats.iter().enumerate() {
            ensure!(
                s.seat != 0
                    && Vec3::from(s.position).is_finite()
                    && (0.0..=2.0).contains(&s.volume)
                    && self.seats[..i]
                        .iter()
                        .all(|other| other.seat != s.seat
                            && (s.peer.is_none() || s.peer != other.peer)),
                "Invalid voice seat"
            );
        }
        Ok(())
    }
    fn gains(&self, seat: &Seat, range: f32) -> [f32; 2] {
        let Some(listener) = self.seat(self.local) else {
            return [0.; 2];
        };
        let delta = Vec3::from(seat.position) - Vec3::from(listener.position);
        let distance = delta.length();
        if distance >= range {
            return [0.; 2];
        }
        let near = self.near.min(range * 0.9);
        let t = ((distance - near) / (range - near)).clamp(0., 1.);
        let gain = self.volume
            * seat.volume
            * (1. - t * t * (3. - 2. * t))
            * if seat.muffled { 0.45 } else { 1. };
        let pan = delta
            .normalize_or_zero()
            .dot(Vec3::from(self.right).normalize_or_zero())
            .clamp(-1., 1.);
        [
            gain * ((1. - pan) * 0.5).sqrt(),
            gain * ((1. + pan) * 0.5).sqrt(),
        ]
    }
}

struct Talker {
    identity: u64,
    seq: u32,
    range: f32,
    last: Instant,
    speaker: Option<Speaker>,
    level: f32,
}
impl Talker {
    fn accepts(&self, h: Header) -> bool {
        self.identity != h.identity || (h.seq.wrapping_sub(self.seq) as i32) > 0
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Capture {
    Off,
    Monitor,
    Live,
}
pub(super) struct Voice {
    port: SocketPort,
    prompt: Option<JoinHandle<bool>>,
    allowed: Option<bool>,
    rate: Option<u32>,
    capture: Capture,
    draining: bool,
    last: Instant,
    seq: u32,
    streams: HashMap<u8, Talker>,
    scratch: Vec<u8>,
}
impl Voice {
    pub fn new(port: &SocketPort) -> Self {
        Self {
            port: port.clone(),
            prompt: None,
            allowed: None,
            rate: None,
            capture: Capture::Off,
            draining: false,
            last: Instant::now(),
            seq: 0,
            streams: HashMap::new(),
            scratch: Vec::new(),
        }
    }
    #[cfg(test)]
    pub(super) fn simulate_consent(&mut self) {
        self.allowed = Some(true);
    }

    fn stop(&mut self) {
        if self.capture != Capture::Off {
            self.port.call(&mut Frame::new(VOICE_STOP), &mut []);
            self.draining = true;
            self.capture = Capture::Off;
        }
    }
    pub fn expire(&mut self) {
        if self.last.elapsed() > Duration::from_millis(300) {
            self.stop();
            self.streams.clear();
        }
        // Never send trailing microphone data to a different audience.
        if self.draining {
            let code = self
                .port
                .call(&mut Frame::new(VOICE_READ), &mut self.scratch);
            self.draining = matches!(code, OK | BUSY);
        }
    }
    fn consent(&mut self, owner: &str, gesture: &mut bool) -> Result<Value> {
        if self.prompt.is_none() && self.allowed != Some(true) {
            ensure!(std::mem::take(gesture), "Click to enable the microphone");
            let message = format!(
                "Allow {owner} to use your microphone for Steam voice in this session?\n\nWhile the game has focus, this mod can send your voice through the lobby host to other players. Only allow games and hosts you trust."
            );
            self.prompt = Some(
                std::thread::Builder::new()
                    .name("voice-consent".into())
                    .spawn(move || whatever_platform::microphone_consent(&message) == Some(true))?,
            );
            self.allowed = None;
        }
        Ok(Value::Null)
    }
    fn capture(&mut self, want: Capture) -> (Option<Vec<u8>>, bool) {
        if self.capture != want {
            self.stop();
        }
        if want == Capture::Off || self.draining {
            return (None, false);
        }
        if self.capture == Capture::Off {
            if self.port.call(&mut Frame::new(VOICE_START), &mut []) != OK {
                return (None, true);
            }
            self.capture = want;
        }
        let mut f = Frame::new(VOICE_READ);
        match self.port.call(&mut f, &mut self.scratch) {
            OK if (1..=voice_wire::LIMIT).contains(&(f.len as usize)) => {
                (Some(self.scratch[..f.len as usize].to_vec()), false)
            }
            OK | BUSY => (None, false),
            _ => {
                self.stop();
                (None, true)
            }
        }
    }
    fn accept(
        &mut self,
        h: Header,
        data: &[u8],
        scene: &Scene,
        audio: &AudioManager,
        play: bool,
    ) -> bool {
        let Some(seat) = scene.seat(h.seat) else {
            return false;
        };
        if h.range == 0 || self.streams.get(&h.seat).is_some_and(|s| !s.accepts(h)) {
            return false;
        }
        let range = (h.range as f32 / 100.).min(scene.max_range);
        let gains = scene.gains(seat, range);
        let stream = self.streams.entry(h.seat).or_insert_with(|| Talker {
            identity: h.identity,
            seq: h.seq,
            range,
            last: Instant::now(),
            speaker: None,
            level: 0.,
        });
        if stream.identity != h.identity {
            stream.speaker = None;
            stream.level = 0.;
        }
        stream.identity = h.identity;
        stream.last = Instant::now();
        stream.seq = h.seq;
        stream.range = range;
        if play && gains == [0.; 2] {
            stream.speaker = None;
            stream.level = 0.;
            return true;
        }
        let rate = self.rate.unwrap_or_default();
        if rate == 0 {
            return true;
        }
        let mut f = Frame {
            len: data.len() as u32,
            value: rate,
            ..Frame::new(VOICE_DECODE)
        };
        self.scratch[..data.len()].copy_from_slice(data);
        if self.port.call(&mut f, &mut self.scratch) != OK {
            return false;
        }
        let Some(pcm) = self.scratch[data.len()..].get(..f.len as usize) else {
            return false;
        };
        if pcm.len() < 2 || pcm.len() > rate as usize / 2 || pcm.len() % 2 != 0 {
            return false;
        }
        let energy = pcm
            .chunks_exact(2)
            .map(|p| (i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.).powi(2))
            .sum::<f32>();
        stream.level = ((energy / (pcm.len() / 2) as f32).sqrt() * 8.)
            .min(1.)
            .max(stream.level * 0.6);
        if play {
            if stream.speaker.is_none() {
                stream.speaker = audio.voice_sink().map(|s| Speaker::new(s, rate));
            }
            if let Some(s) = &stream.speaker {
                s.mix(gains, seat.muffled, pcm);
            }
        } else {
            stream.speaker = None;
        }
        true
    }
}
impl Drop for Voice {
    fn drop(&mut self) {
        self.stop();
    }
}

fn permitted(port: &SocketPort, id: u64) -> bool {
    id != 0
        && port.call(
            &mut Frame {
                id,
                ..Frame::new(VOICE_ALLOWED)
            },
            &mut [],
        ) == OK
}
fn route(
    sockets: &HashMap<u32, Socket>,
    scene: &Scene,
    client: bool,
    h: Header,
    data: &[u8],
    port: &SocketPort,
) {
    let Some(source) = scene.seat(h.seat) else {
        return;
    };
    for socket in sockets.values() {
        let Some(peer) = socket.peer() else {
            continue;
        };
        if socket.identity == h.identity {
            continue;
        }
        if !client {
            let Some(dest) = scene.seats.iter().find(|s| s.peer.as_deref() == Some(peer)) else {
                continue;
            };
            if Vec3::from(source.position).distance(dest.position.into()) >= h.range as f32 / 100. {
                continue;
            }
        }
        if permitted(port, socket.identity) {
            voice_wire::send(h, data, |bytes| socket.send_voice(bytes));
        }
    }
}
impl NetworkRegistry {
    pub(crate) fn silence_voice(&mut self) {
        if let Some(s) = &mut self.steam.session {
            s.voice.stop();
        }
    }
    pub(crate) fn voice(
        &mut self,
        owner: &str,
        mut request: Value,
        audio: &AudioManager,
        focused: bool,
        gesture: &mut bool,
    ) -> Result<Value> {
        let s = self
            .steam
            .session
            .as_mut()
            .context("No active Steam voice session")?;
        ensure!(
            s.lobby.is_some()
                && self
                    .registrations
                    .get(&s.binding.registration)
                    .is_some_and(|r| r.owner == owner),
            "Steam session belongs to another mod"
        );
        let v = &mut s.voice;
        if request["action"] == "request" {
            ensure!(focused, "Focus the game first");
            return v.consent(owner, gesture);
        }
        let scene: Scene = serde_json::from_value(request["scene"].take())?;
        scene.validate()?;
        if v.prompt.as_ref().is_some_and(|p| p.is_finished()) {
            v.allowed = Some(v.prompt.take().is_some_and(|p| p.join().unwrap_or(false)));
        }
        if v.rate.is_none() {
            let mut f = Frame::new(VOICE_RATE);
            v.rate = Some(
                if v.port.call(&mut f, &mut []) == OK && (11025..=48000).contains(&f.value) {
                    f.value
                } else {
                    0
                },
            );
            v.scratch.resize(MAX_MESSAGE, 0);
        }
        let available = v.rate != Some(0);
        v.last = Instant::now();
        let client = s.binding.client;
        let want =
            if available && focused && v.allowed == Some(true) && scene.seat(scene.local).is_some()
            {
                if scene.monitor {
                    Capture::Monitor
                } else if scene.transmit {
                    Capture::Live
                } else {
                    Capture::Off
                }
            } else {
                Capture::Off
            };
        let (data, failed) = v.capture(want);
        if let Some(bytes) = data {
            v.seq = v.seq.wrapping_add(1);
            let h = Header {
                seat: scene.local,
                identity: s.local,
                seq: v.seq,
                range: (scene.range * 100.).round() as u16,
            };
            if v.accept(h, &bytes, &scene, audio, want == Capture::Monitor) && want == Capture::Live
            {
                route(&s.sockets, &scene, client, h, &bytes, &v.port);
            }
        }
        let mut relay = Vec::new();
        for socket in s.sockets.values_mut() {
            let seat = scene
                .seats
                .iter()
                .find(|t| t.peer.is_some() && t.peer.as_deref() == socket.peer())
                .map(|t| t.seat);
            while let Some((mut h, bytes)) = socket.voice.pop() {
                if !client {
                    let Some(id) = seat else {
                        continue;
                    };
                    h.seat = id;
                    h.identity = socket.identity;
                }
                h.range = h.range.min((scene.max_range * 100.).round() as u16);
                if h.seat == scene.local || h.identity == s.local || !permitted(&v.port, h.identity)
                {
                    continue;
                }
                if v.accept(h, &bytes, &scene, audio, true) && !client {
                    relay.push((h, bytes));
                }
            }
        }
        for (h, bytes) in relay {
            route(&s.sockets, &scene, false, h, &bytes, &v.port);
        }
        let mut levels = HashMap::new();
        v.streams.retain(|id, stream| {
            let Some(seat) = scene.seat(*id) else {
                return false;
            };
            let age = stream.last.elapsed().as_secs_f32();
            if age > 1. {
                return false;
            }
            let gain = scene.gains(seat, stream.range);
            let local = *id == scene.local;
            if (local && want != Capture::Monitor) || gain == [0.; 2] {
                stream.speaker = None;
            } else if let Some(s) = &stream.speaker {
                s.mix(gain, seat.muffled, &[]);
            }
            if age < 0.24 && ((local && want != Capture::Off) || (!local && gain != [0.; 2])) {
                levels.insert(*id, stream.level * ((0.24 - age) / 0.14).min(1.));
            }
            true
        });
        Ok(
            json!({"available":available,"granted":v.allowed,"pending":v.prompt.is_some(),"failed":failed,
            "transmitting":v.capture==Capture::Live,"monitoring":v.capture==Capture::Monitor,"levels":levels}),
        )
    }
}
