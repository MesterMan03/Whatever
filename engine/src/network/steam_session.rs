//! A listen server owns exactly one lobby. Lobby membership controls admission
//! and the lobby owner must match the transport's authenticated Steam identity.
use super::{
    steam_peer::{Binding, Socket},
    transport::Event,
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use whatever_platform::gaming::{SocketPort, socket_api::*};

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Host {
        max_clients: usize,
        friends_only: bool,
        virtual_port: u32,
    },
    Join {
        lobby: u64,
    },
}

pub(super) struct Session {
    pub binding: Binding,
    pub attempt: u64,
    pub lobby: Option<u64>,
    pub listener: u32,
    port: SocketPort,
    goal: Goal,
    game: String,
    pub(super) local: u64,
    pub(super) voice: super::steam_voice::Voice,
    owner: u64,
    since: Instant,
    last_check: Instant,
    offline: Option<Instant>,
    pub(super) sockets: HashMap<u32, Socket>,
    buffer: Vec<u8>,
}
impl Session {
    pub fn start(
        port: &SocketPort,
        game: &str,
        binding: Binding,
        attempt: u64,
        goal: Goal,
    ) -> Result<Self> {
        ensure!(
            binding.specification.packets.len() <= u16::MAX as usize,
            "Steam reserves packet ID 65535 for voice"
        );
        let mut status = Frame::new(STATUS);
        ensure!(
            port.call(&mut status, &mut []) == OK && status.value != 0 && status.id != 0,
            "Sign in to Steam and try again"
        );
        let mut request = match goal {
            Goal::Host {
                max_clients,
                friends_only,
                virtual_port,
            } => {
                ensure!(
                    (1..=249).contains(&max_clients),
                    "Steam maxClients must be between 1 and 249"
                );
                ensure!(
                    virtual_port < 1000,
                    "Steam virtual ports must be between 0 and 999"
                );
                Frame {
                    value: max_clients as u32 + 1,
                    listener: u32::from(friends_only),
                    ..Frame::new(CREATE)
                }
            }
            Goal::Join { lobby } => Frame {
                id: lobby,
                ..Frame::new(JOIN)
            },
        };
        request.tag = attempt;
        ensure!(
            port.call(&mut request, &mut []) == OK,
            "Steam matchmaking unavailable"
        );
        let now = Instant::now();
        Ok(Self {
            binding,
            attempt,
            lobby: None,
            listener: 0,
            port: port.clone(),
            goal,
            game: game.into(),
            local: status.id,
            voice: super::steam_voice::Voice::new(port),
            owner: 0,
            since: now,
            last_check: now,
            offline: None,
            sockets: HashMap::new(),
            buffer: vec![0; MAX_MESSAGE],
        })
    }
    pub fn wants(&self, id: u64) -> bool {
        self.lobby == Some(id) || matches!(self.goal,Goal::Join{lobby} if lobby==id)
    }
    fn publish(
        &mut self,
        lobby: u64,
        virtual_port: u32,
        friends_only: bool,
        events: &mut VecDeque<Event>,
    ) -> Result<()> {
        self.owner = self.local;
        let mut listen = Frame {
            value: virtual_port,
            ..Frame::new(LISTEN)
        };
        ensure!(
            self.port.call(&mut listen, &mut []) == OK && listen.listener != 0,
            "Steam could not open this virtual port"
        );
        self.listener = listen.listener;
        let mut data = serde_json::to_vec(
            &json!({"protocol":2,"game":self.game,"wire":self.binding.specification.fingerprint,"host":self.local.to_string(),"port":virtual_port}),
        )?;
        let mut publish = Frame {
            id: lobby,
            len: data.len() as u32,
            ..Frame::new(PUBLISH)
        };
        if self.port.call(&mut publish, &mut data) != OK {
            self.listener = 0;
            self.port.call(
                &mut Frame {
                    listener: listen.listener,
                    ..Frame::new(STOP)
                },
                &mut [],
            );
            bail!("Steam could not publish the session");
        }
        let info = json!({"address":format!("steam://{lobby}"),"lobbyId":lobby.to_string(),"transport":"steam","visibility":if friends_only{"friends"}else{"private"}});
        events.push_back(Event::Response {
            registration: self.binding.registration.clone(),
            token: self.binding.token.clone(),
            result: Ok(info),
        });
        Ok(())
    }
    fn connect(&mut self, lobby: u64) -> Result<()> {
        let mut lookup = Frame {
            id: lobby,
            ..Frame::new(OWNER)
        };
        let mut data = [0u8; 1024];
        match self.port.call(&mut lookup, &mut data) {
            EMPTY => {
                ensure!(
                    self.since.elapsed() < Duration::from_secs(8),
                    "No compatible Whatever session in this lobby"
                );
                return Ok(());
            }
            OK => {}
            _ => bail!("Steam lobby data unavailable"),
        }
        let bytes = data
            .get(..lookup.len as usize)
            .context("oversized lobby data")?;
        let info: Value = serde_json::from_slice(bytes).context("invalid Steam lobby data")?;
        ensure!(
            info["protocol"] == 2 && info["game"] == self.game,
            "This lobby belongs to a different game or protocol"
        );
        ensure!(
            info["wire"] == self.binding.specification.fingerprint,
            "Different packet definitions. Use matching game builds"
        );
        let owner = lookup.tag;
        let expected_host = owner.to_string();
        ensure!(
            owner != 0 && info["host"].as_str() == Some(expected_host.as_str()),
            "The original host left this Steam lobby"
        );
        let virtual_port = info["port"]
            .as_u64()
            .filter(|v| *v < 1000)
            .context("invalid Steam virtual port")?;
        let mut dial = Frame {
            id: owner,
            value: virtual_port as u32,
            ..Frame::new(CONNECT)
        };
        ensure!(
            self.port.call(&mut dial, &mut []) == OK && dial.handle != 0,
            "{}",
            if owner == self.local {
                "Both windows use one Steam account. Host and join under This PC / LAN, or use different Steam accounts"
            } else {
                "Steam could not reach the lobby host"
            }
        );
        self.owner = owner;
        self.sockets.insert(
            dial.handle,
            Socket::new(&self.port, dial.handle, owner, false),
        );
        Ok(())
    }
    pub fn signal(&mut self, f: Frame, events: &mut VecDeque<Event>) -> Result<()> {
        match f.op {
            CREATED | JOINED if self.lobby.is_none() => {
                ensure!(
                    f.id != 0,
                    "{}",
                    if self.binding.client {
                        "Steam could not join. Check the lobby ID, invitation, privacy and open slots"
                    } else {
                        "Steam could not create the lobby"
                    }
                );
                self.lobby = Some(f.id);
                self.since = Instant::now();
                match self.goal {
                    Goal::Host {
                        virtual_port,
                        friends_only,
                        ..
                    } => {
                        ensure!(f.op == CREATED, "unexpected Steam lobby response");
                        self.publish(f.id, virtual_port, friends_only, events)?;
                    }
                    Goal::Join { lobby } => {
                        ensure!(f.op == JOINED && lobby == f.id, "unexpected Steam lobby");
                        self.connect(lobby)?;
                    }
                }
            }
            STATE => self.state(f, events)?,
            _ => {}
        }
        Ok(())
    }

    fn state(&mut self, f: Frame, events: &mut VecDeque<Event>) -> Result<()> {
        if let Some(socket) = self.sockets.get_mut(&f.handle) {
            let mismatch = f.id != 0 && f.id != socket.identity;
            if mismatch || matches!(f.value, 0 | 4 | 5) || (f.value == 3 && f.id == 0) {
                let reason = if mismatch {
                    "Steam peer identity changed"
                } else if f.value == 5 {
                    "Lost connection to Steam peer"
                } else {
                    "Steam peer disconnected"
                };
                if self.binding.client {
                    bail!("{reason}");
                }
                socket.disconnect(&self.binding, events, reason.into());
                self.sockets.remove(&f.handle);
            } else if f.value == 3 {
                socket.ready = true;
            }
        } else if f.value == 1 && f.listener != 0 {
            let allowed = matches!(self.goal,Goal::Host{max_clients,..} if self.sockets.len()<max_clients)
                && f.listener == self.listener
                && f.id != 0
                && !self.sockets.values().any(|s| s.identity == f.id);
            if allowed {
                self.sockets
                    .insert(f.handle, Socket::new(&self.port, f.handle, f.id, true));
            } else {
                self.port.call(
                    &mut Frame {
                        handle: f.handle,
                        ..Frame::new(CLOSE)
                    },
                    &mut [],
                );
            }
        }
        Ok(())
    }
    fn heartbeat(&mut self, lobby: u64) -> Result<bool> {
        if self.last_check.elapsed() < Duration::from_secs(1) {
            return Ok(false);
        }
        self.last_check = Instant::now();
        let mut status = Frame::new(STATUS);
        if self.port.call(&mut status, &mut []) != OK || status.value == 0 {
            let since = self.offline.get_or_insert_with(Instant::now);
            ensure!(
                since.elapsed() < Duration::from_secs(10),
                "Steam went offline"
            );
            return Ok(false);
        }
        self.offline = None;
        ensure!(status.id == self.local, "Steam account changed");
        let mut own = Frame {
            id: lobby,
            tag: self.local,
            ..Frame::new(MEMBER)
        };
        ensure!(
            self.port.call(&mut own, &mut []) == OK && own.value != 0 && own.tag == self.owner,
            "Steam lobby closed or host changed"
        );
        Ok(true)
    }
    pub fn pump(&mut self, events: &mut VecDeque<Event>) -> Result<()> {
        self.voice.expire();
        let Some(lobby) = self.lobby else {
            ensure!(
                self.since.elapsed() < Duration::from_secs(20),
                "Steam lobby request timed out"
            );
            return Ok(());
        };
        if self.owner == 0 {
            return self.connect(lobby);
        }
        let check = self.heartbeat(lobby)?;
        let mut failure = None;
        self.sockets.retain(|_, socket| {
            let step = (|| -> Result<()> {
                if socket.waiting_member || check {
                    let mut member = Frame {
                        id: lobby,
                        tag: socket.identity,
                        ..Frame::new(MEMBER)
                    };
                    let valid = self.port.call(&mut member, &mut []) == OK
                        && member.value == 1
                        && member.tag == self.owner;
                    // Steam may deliver the connection before its lobby update.
                    // Never accept it during this grace period.
                    if !valid
                        && socket.waiting_member
                        && socket.since.elapsed() < Duration::from_secs(2)
                    {
                        return Ok(());
                    }
                    ensure!(valid, "Peer is no longer in the Steam lobby");
                    if socket.waiting_member {
                        socket.accept()?;
                    }
                }
                socket.pump(&self.binding, lobby, &mut self.buffer, events)
            })();
            if let Err(e) = step {
                if self.binding.client {
                    failure = Some(e);
                    return true;
                }
                socket.disconnect(&self.binding, events, e.to_string());
                return false;
            }
            true
        });
        failure.map_or(Ok(()), Err)
    }
    pub fn fail(&self, events: &mut VecDeque<Event>, reason: String) {
        let b = &self.binding;
        if b.client
            && self
                .sockets
                .values()
                .any(|s| s.disconnect(b, events, reason.clone()))
        {
            return;
        }
        let registration = b.registration.clone();
        let token = b.token.clone();
        if self.listener != 0 {
            events.push_back(Event::Stopped {
                registration,
                token,
                reason,
            });
        } else {
            events.push_back(Event::Response {
                registration,
                token,
                result: Err(reason),
            });
        }
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.sockets.clear();
        if self.listener != 0 {
            self.port.call(
                &mut Frame {
                    listener: self.listener,
                    ..Frame::new(STOP)
                },
                &mut [],
            );
        }
        if let Some(id) = self.lobby.take() {
            self.port.call(
                &mut Frame {
                    id,
                    ..Frame::new(LEAVE)
                },
                &mut [],
            );
        }
    }
}
