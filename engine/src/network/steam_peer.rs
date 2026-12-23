//! The same typed packet codec and callback backpressure as QUIC. The native
//! handle stays inside this module and can never be chosen by a script.
use super::{
    schema::CompiledSpecification,
    steam_frame::{Receiving, Sending},
    transport::{Event, Outgoing, Peer, decode_incoming},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot, watch};
use whatever_platform::gaming::{SocketPort, socket_api::*};

pub(super) struct Binding {
    pub registration: String,
    pub token: String,
    pub specification: Arc<CompiledSpecification>,
    pub client: bool,
}

fn hello(binding: &Binding, lobby: u64, sender_is_client: bool) -> Vec<u8> {
    let mut msg = b"WHSTEAM\x02".to_vec();
    msg.extend(lobby.to_be_bytes());
    msg.push(u8::from(sender_is_client));
    msg.extend(binding.specification.fingerprint.as_bytes());
    msg
}

pub(super) struct Socket {
    port: SocketPort,
    handle: u32,
    pub identity: u64,
    pub waiting_member: bool,
    pub since: Instant,
    pub ready: bool,
    sent_hello: bool,
    established: Option<Channel>,
    receiving: Receiving,
    pending: Option<Sending>,
    pub voice: super::voice_wire::Inbox,
}
struct Channel {
    id: String,
    packets: mpsc::Receiver<Outgoing>,
    close: watch::Receiver<bool>,
    waiting: Option<oneshot::Receiver<()>>,
    last: Instant,
}
impl Socket {
    pub fn new(port: &SocketPort, handle: u32, identity: u64, incoming: bool) -> Self {
        Self {
            port: port.clone(),
            handle,
            identity,
            waiting_member: incoming,
            since: Instant::now(),
            ready: false,
            sent_hello: false,
            established: None,
            receiving: Receiving::default(),
            pending: None,
            voice: Default::default(),
        }
    }
    pub fn peer(&self) -> Option<&str> {
        self.established.as_ref().map(|ch| ch.id.as_str())
    }
    pub fn send_voice(&self, data: &mut [u8]) -> bool {
        let mut f = Frame {
            handle: self.handle,
            len: data.len() as u32,
            value: 2,
            ..Frame::new(SEND)
        };
        self.port.call(&mut f, data) == OK
    }
    pub fn accept(&mut self) -> Result<()> {
        let mut f = Frame {
            handle: self.handle,
            ..Frame::new(ACCEPT)
        };
        ensure!(
            self.port.call(&mut f, &mut []) == OK,
            "Steam rejected the incoming connection"
        );
        self.waiting_member = false;
        Ok(())
    }
    pub fn disconnect(&self, b: &Binding, events: &mut VecDeque<Event>, reason: String) -> bool {
        if let Some(ch) = self.established.as_ref() {
            events.push_back(Event::Disconnected {
                registration: b.registration.clone(),
                token: b.token.clone(),
                peer: ch.id.clone(),
                reason,
            });
            return true;
        }
        false
    }
    pub fn pump(
        &mut self,
        b: &Binding,
        lobby: u64,
        buf: &mut [u8],
        events: &mut VecDeque<Event>,
    ) -> Result<()> {
        if self.established.is_none() {
            ensure!(
                self.since.elapsed() < Duration::from_secs(22),
                "Steam peer handshake timed out"
            );
        }
        if !self.ready || self.waiting_member {
            return Ok(());
        }
        if !self.sent_hello {
            let mut msg = hello(b, lobby, b.client);
            let mut f = Frame {
                handle: self.handle,
                len: msg.len() as u32,
                ..Frame::new(SEND)
            };
            match self.port.call(&mut f, &mut msg) {
                OK => self.sent_hello = true,
                BUSY => return Ok(()),
                _ => bail!("Steam handshake send failed"),
            }
        }
        if let Some(channel) = self.established.as_mut() {
            ensure!(
                !*channel.close.borrow() && channel.close.has_changed().is_ok(),
                "connection closed"
            );
            // A handler may await a send. Keep writing until the read callback
            // finishes, without accepting a second event for the same peer.
            for _ in 0..8 {
                if self.pending.is_none() {
                    match channel.packets.try_recv() {
                        Ok(packet) => self.pending = Some(Sending::new(packet)?),
                        Err(mpsc::error::TryRecvError::Empty) => break,
                        Err(_) => bail!("outbound Steam queue closed"),
                    }
                }
                let pending = self
                    .pending
                    .as_mut()
                    .context("missing outbound Steam packet")?;
                let (size, value) = pending.write(buf);
                let mut f = Frame {
                    handle: self.handle,
                    len: size as u32,
                    value,
                    ..Frame::new(SEND)
                };
                match self.port.call(&mut f, buf) {
                    OK => {
                        if pending.advance() {
                            self.pending = None;
                        }
                    }
                    BUSY => break,
                    _ => bail!("Steam send failed"),
                }
            }
            if let Some(waiting) = channel.waiting.as_mut() {
                match waiting.try_recv() {
                    Ok(()) => channel.waiting = None,
                    Err(oneshot::error::TryRecvError::Empty) => {
                        ensure!(
                            channel.last.elapsed() < Duration::from_secs(60),
                            "Steam packet handler timed out"
                        );
                        return Ok(());
                    }
                    Err(_) => bail!("Steam callback cancelled"),
                }
            }
        }
        for _ in 0..8 {
            let mut f = Frame {
                handle: self.handle,
                ..Frame::new(READ)
            };
            match self.port.call(&mut f, buf) {
                OK => {}
                EMPTY => break,
                _ => bail!("Steam connection closed or oversized message"),
            }
            let bytes = buf
                .get(..f.len as usize)
                .context("oversized Steam message")?;
            if self.established.is_none() {
                // A later unreliable datagram may arrive before the first
                // reliable packet. Never dispatch it before the handshake.
                if f.value != 0 {
                    continue;
                }
                ensure!(
                    bytes == hello(b, lobby, !b.client),
                    "incompatible Steam peer or packet definitions"
                );
                let id = format!("steam:{}:{}", self.identity, self.handle);
                let (peer, packets, close) = Peer::steam(id.clone(), self.identity, lobby);
                let (ack, rx) = oneshot::channel();
                self.established = Some(Channel {
                    id,
                    packets,
                    close,
                    waiting: Some(rx),
                    last: Instant::now(),
                });
                events.push_back(Event::Connected {
                    registration: b.registration.clone(),
                    token: b.token.clone(),
                    peer,
                    ack,
                    client: b.client,
                });
                break;
            }
            if f.value != 0 && bytes.starts_with(&super::voice_wire::PREFIX) {
                self.voice.receive(bytes);
                continue;
            }
            if let Some((packet, delivery)) = self.receiving.push(bytes, f.value != 0)? {
                let packet = decode_incoming(&b.specification, b.client, &packet)?;
                let channel = self.established.as_mut().context("missing Steam channel")?;
                let (ack, rx) = oneshot::channel();
                channel.waiting = Some(rx);
                channel.last = Instant::now();
                events.push_back(Event::Packet {
                    registration: b.registration.clone(),
                    token: b.token.clone(),
                    peer: channel.id.clone(),
                    packet,
                    delivery,
                    ack,
                });
                break;
            }
        }
        Ok(())
    }
}
impl Drop for Socket {
    fn drop(&mut self) {
        let _ = self.port.call(
            &mut Frame {
                handle: self.handle,
                ..Frame::new(CLOSE)
            },
            &mut [],
        );
    }
}
