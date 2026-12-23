//! Steam client networking uses the existing game-services callback pump.
//! The store has one ordinary lobby per user, so a client can own one Steam
//! endpoint at a time. QUIC endpoints are independent of this driver.
use super::{
    NetworkRegistry, NetworkRequest,
    steam_peer::Binding,
    steam_session::{Goal, Session},
    transport::Event,
};
use crate::runtime::RuntimeMode;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::VecDeque;
use whatever_platform::gaming::{SocketPort, socket_api::*};

#[derive(Default)]
pub(super) struct Driver {
    port: Option<SocketPort>,
    game: String,
    pub(super) session: Option<Session>,
    generation: u64,
    invitation: Option<(u64, bool)>,
    pub events: VecDeque<Event>,
}

fn lobby_id(value: &str) -> Result<u64> {
    ensure!(
        (16..=20).contains(&value.len()) && value.bytes().all(|v| v.is_ascii_digit()),
        "Enter the numeric Steam lobby ID"
    );
    let id = value.parse::<u64>().context("invalid Steam lobby ID")?;
    ensure!(id.to_string() == value && id != 0, "invalid Steam lobby ID");
    Ok(id)
}

impl NetworkRegistry {
    pub(crate) fn with_store(mut self, port: Option<SocketPort>, game: &str) -> Self {
        if port.is_some() {
            let args = std::env::args_os().skip(1).collect::<Vec<_>>();
            if let Some(id) = args
                .windows(2)
                .find(|a| a[0] == "+connect_lobby")
                .and_then(|a| a[1].to_str())
                .and_then(|value| lobby_id(value).ok())
            {
                // Launcher arguments are untrusted hints. Surface the same
                // confirmation UI as a live GameLobbyJoinRequested callback.
                self.steam.invitation = Some((id, true));
            }
        }
        self.steam.port = port;
        self.steam.game = game.into();
        self
    }
    pub(crate) fn detach_store(&mut self) {
        if let Some(session) = self.steam.session.take() {
            session.fail(&mut self.steam.events, "Steam services stopped".to_string());
        }
        self.steam.port = None;
        self.steam.invitation = None;
    }
    pub(super) fn dispatch_steam(
        &mut self,
        owner: &str,
        mode: RuntimeMode,
        request: NetworkRequest,
        token: &str,
    ) -> Option<Result<Value>> {
        let result = (|| -> Result<Option<Value>> {
            ensure!(
                mode == RuntimeMode::Client,
                "Steam lobbies require client mode"
            );
            let (id, goal) = match request {
                NetworkRequest::SteamStatus {} => return Ok(Some(self.steam.status())),
                NetworkRequest::DismissSteamInvite { lobby_id: raw } => {
                    let id = lobby_id(&raw)?;
                    if self
                        .steam
                        .invitation
                        .is_some_and(|(pending, _)| pending == id)
                    {
                        self.steam.invitation = None;
                    }
                    return Ok(Some(Value::Null));
                }
                NetworkRequest::InviteSteam { registration_id } => {
                    let reg = self
                        .registrations
                        .get(&registration_id)
                        .context("unknown registration")?;
                    ensure!(
                        reg.owner == owner
                            && reg.runtime == mode
                            && reg.side == RuntimeMode::Server
                            && reg.listening,
                        "invitations require an owned Steam listener"
                    );
                    self.steam.invite(&registration_id)?;
                    return Ok(Some(Value::Null));
                }
                NetworkRequest::ListenSteam {
                    registration_id,
                    max_clients,
                    friends_only,
                    virtual_port,
                } => (
                    registration_id,
                    Goal::Host {
                        max_clients,
                        friends_only,
                        virtual_port,
                    },
                ),
                NetworkRequest::ConnectSteam {
                    registration_id,
                    lobby_id: raw,
                } => (
                    registration_id,
                    Goal::Join {
                        lobby: lobby_id(&raw)?,
                    },
                ),
                _ => bail!("unexpected Steam operation"),
            };
            let reg = self
                .registrations
                .get_mut(&id)
                .context("unknown registration")?;
            let client = matches!(goal, Goal::Join { .. });
            ensure!(
                reg.owner == owner
                    && reg.runtime == mode
                    && (reg.side == RuntimeMode::Client) == client,
                "Steam operation requires an owned registration on the correct side"
            );
            ensure!(
                reg.token.is_none(),
                "network registration is already active"
            );
            let binding = Binding {
                registration: id,
                token: token.into(),
                specification: reg.compiled.clone(),
                client,
            };
            self.steam.start(binding, goal)?;
            reg.token = Some(token.into());
            reg.pending = Some(token.into());
            Ok(None)
        })();
        result.transpose()
    }
}
impl Driver {
    fn status(&self) -> Value {
        let mut f = Frame::new(STATUS);
        let available = self
            .port
            .as_ref()
            .is_some_and(|p| p.call(&mut f, &mut []) == OK);
        let invitation = self
            .invitation
            .map(|(id, accepted)| json!({"lobbyId":id.to_string(),"accepted":accepted}));
        json!({"available":available,"online":available && f.value!=0,"overlay":available && f.listener!=0,"invitation":invitation})
    }
    fn invite(&self, id: &str) -> Result<()> {
        let session = self
            .session
            .as_ref()
            .filter(|s| s.binding.registration == id && s.listener != 0)
            .context("no active Steam lobby")?;
        let port = self.port.as_ref().context("Steam unavailable")?;
        let mut status = Frame::new(STATUS);
        ensure!(
            port.call(&mut status, &mut []) == OK && status.listener != 0,
            "Steam overlay unavailable. Friends can join a friends-only lobby by ID"
        );
        let mut invite = Frame {
            id: session.lobby.context("missing Steam lobby")?,
            ..Frame::new(INVITE)
        };
        ensure!(
            port.call(&mut invite, &mut []) == OK,
            "Steam invite dialog unavailable"
        );
        Ok(())
    }
    fn start(&mut self, binding: Binding, goal: Goal) -> Result<()> {
        ensure!(
            self.session.is_none(),
            "Leave your current Steam lobby first"
        );
        let port = self
            .port
            .as_ref()
            .context("Steam unavailable. Start Steam, sign in and reopen the game")?;
        self.generation = self
            .generation
            .checked_add(1)
            .context("no more Steam request IDs")?;
        self.session = Some(Session::start(
            port,
            &self.game,
            binding,
            self.generation,
            goal,
        )?);
        if let Goal::Join { lobby } = goal
            && self.invitation.is_some_and(|(id, _)| id == lobby)
        {
            self.invitation = None;
        }
        Ok(())
    }
    pub fn stop(&mut self, id: &str) {
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.binding.registration == id)
        {
            self.session = None;
        }
    }
    fn fail(&mut self, error: anyhow::Error) {
        if let Some(s) = self.session.take() {
            s.fail(&mut self.events, error.to_string());
        }
    }
    pub fn pump(&mut self) {
        let Some(port) = self.port.clone() else {
            return;
        };
        for _ in 0..128 {
            let mut f = Frame::new(POLL);
            match port.call(&mut f, &mut []) {
                EMPTY => break,
                OK => {}
                _ => {
                    self.fail(anyhow::anyhow!("Steam networking unavailable"));
                    break;
                }
            }
            if matches!(f.op, REQUESTED | INVITED) {
                if f.id != 0
                    && !self.session.as_ref().is_some_and(|s| s.wants(f.id))
                    && (f.op == REQUESTED || !self.invitation.is_some_and(|(_, accepted)| accepted))
                {
                    self.invitation = Some((f.id, f.op == REQUESTED));
                }
                continue;
            }
            // A cancellation cannot retract an in-flight matchmaking request.
            // Leave a lobby received late, unless a newer request owns it.
            if matches!(f.op, CREATED | JOINED)
                && !self.session.as_ref().is_some_and(|s| s.attempt == f.tag)
            {
                if f.id != 0 && !self.session.as_ref().is_some_and(|s| s.wants(f.id)) {
                    port.call(
                        &mut Frame {
                            id: f.id,
                            ..Frame::new(LEAVE)
                        },
                        &mut [],
                    );
                }
                continue;
            }
            if let Some(s) = self.session.as_mut() {
                if let Err(e) = s.signal(f, &mut self.events) {
                    self.fail(e);
                }
            } else if f.op == STATE && f.listener != 0 && f.value == 1 {
                port.call(
                    &mut Frame {
                        handle: f.handle,
                        ..Frame::new(CLOSE)
                    },
                    &mut [],
                );
            }
        }
        if let Some(s) = self.session.as_mut()
            && let Err(e) = s.pump(&mut self.events)
        {
            self.fail(e);
        }
    }
}
