//! The Steam bridge owns callbacks and the one initialized Steam client.
//! The network registry in the main binary owns endpoints and packet policy.
use super::{client::SESSION, socket_api::*, sockets};
use std::{
    ffi::c_void,
    ptr,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
};
use steamworks::{
    Callback, CallbackHandle, Client, GameLobbyJoinRequested, LobbyId, LobbyType, sys,
};

struct Invitation(u64);
// SAFETY: LobbyInvite_t is emitted for incoming invitations, even when
// the Steam overlay is unavailable. The callback never joins automatically.
unsafe impl Callback for Invitation {
    const ID: i32 = sys::LobbyInvite_t_k_iCallback as i32;
    unsafe fn from_raw(p: *mut c_void) -> Self {
        // SAFETY: Steam passes its LobbyInvite_t for this callback ID.
        Self(unsafe {
            ptr::addr_of!((*p.cast::<sys::LobbyInvite_t>()).m_ulSteamIDLobby).read_unaligned()
        })
    }
}
const KEY: &str = "whatever.session";

pub(crate) struct Hub {
    _callbacks: [CallbackHandle; 3],
    events: Receiver<Frame>,
    tx: SyncSender<Frame>,
    relay: bool,
}
impl Hub {
    pub fn new(client: &Client) -> Self {
        let (tx, events) = mpsc::sync_channel(1024);
        let state = tx.clone();
        let requests = tx.clone();
        let invites = tx.clone();
        let callbacks = [
            client.register_callback(move |s: sockets::Change| {
                let _ = state.try_send(s.0);
            }),
            client.register_callback(move |s: GameLobbyJoinRequested| {
                let _ = requests.try_send(Frame {
                    id: s.lobby_steam_id.raw(),
                    ..Frame::new(REQUESTED)
                });
            }),
            client.register_callback(move |s: Invitation| {
                let _ = invites.try_send(Frame {
                    id: s.0,
                    ..Frame::new(INVITED)
                });
            }),
        ];
        Self {
            _callbacks: callbacks,
            events,
            tx,
            relay: false,
        }
    }
    fn call(&mut self, client: &Client, frame: &mut Frame, bytes: &mut [u8]) -> i32 {
        if matches!(frame.op, CREATE | JOIN | LISTEN | CONNECT) && !self.relay {
            client.networking_utils().init_relay_network_access();
            self.relay = true;
        }
        let lobby = LobbyId::from_raw(frame.id);
        match frame.op {
            VOICE_RATE..=VOICE_ALLOWED => return crate::voice::call(frame, bytes),
            STATUS => {
                let user = client.user();
                frame.id = user.steam_id().raw();
                frame.value = u32::from(user.logged_on());
            }
            POLL => match self.events.try_recv() {
                Ok(signal) => *frame = signal,
                Err(TryRecvError::Empty) => return EMPTY,
                Err(TryRecvError::Disconnected) => return ERROR,
            },
            CREATE => {
                if !(2..=250).contains(&frame.value) {
                    return ERROR;
                }
                let kind = if frame.listener == 0 {
                    LobbyType::Private
                } else {
                    LobbyType::FriendsOnly
                };
                let tx = self.tx.clone();
                let tag = frame.tag;
                client
                    .matchmaking()
                    .create_lobby(kind, frame.value, move |r| {
                        let _ = tx.try_send(Frame {
                            tag,
                            id: r.map(|v| v.raw()).unwrap_or_default(),
                            ..Frame::new(CREATED)
                        });
                    });
            }
            JOIN => {
                let tx = self.tx.clone();
                let tag = frame.tag;
                client.matchmaking().join_lobby(lobby, move |r| {
                    let _ = tx.try_send(Frame {
                        tag,
                        id: r.map(|v| v.raw()).unwrap_or_default(),
                        ..Frame::new(JOINED)
                    });
                });
            }
            LEAVE => client.matchmaking().leave_lobby(lobby),
            PUBLISH => {
                let Some(text) = bytes
                    .get(..frame.len as usize)
                    .and_then(|b| std::str::from_utf8(b).ok())
                else {
                    return ERROR;
                };
                if text.len() > 1024
                    || text.contains('\0')
                    || !client.matchmaking().set_lobby_data(lobby, KEY, text)
                {
                    return ERROR;
                }
            }
            OWNER => {
                let mm = client.matchmaking();
                frame.tag = mm.lobby_owner(lobby).raw();
                let Some(text) = mm.lobby_data(lobby, KEY) else {
                    return EMPTY;
                };
                if text.is_empty() {
                    return EMPTY;
                }
                let Some(slice) = bytes.get_mut(..text.len()) else {
                    return ERROR;
                };
                slice.copy_from_slice(text.as_bytes());
                frame.len = text.len() as u32;
            }
            MEMBER => {
                let mm = client.matchmaking();
                frame.value = u32::from(
                    mm.lobby_members(lobby)
                        .iter()
                        .any(|id| id.raw() == frame.tag),
                );
                frame.tag = mm.lobby_owner(lobby).raw();
            }
            INVITE => client.friends().activate_invite_dialog(lobby),
            _ => return ERROR,
        }
        OK
    }
}

// SAFETY: called by the matching versioned platform loader only. The
// interface is borrowed from the live Steam API for this one synchronous call.
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_steam_network_v1(
    sockets: *mut sys::ISteamNetworkingSockets,
    frame: *mut Frame,
    bytes: *mut u8,
    len: usize,
) -> i32 {
    if sockets.is_null() || frame.is_null() || bytes.is_null() || len > MAX_MESSAGE {
        return ERROR;
    }
    std::panic::catch_unwind(|| {
        let Ok(mut guard) = SESSION.lock() else {
            return ERROR;
        };
        let Some(s) = guard.as_mut() else {
            return ERROR;
        };
        // SAFETY: caller provides distinct writable regions of the given
        // sizes and retains ownership throughout the call.
        let (frame, bytes) = unsafe { (&mut *frame, std::slice::from_raw_parts_mut(bytes, len)) };
        if (LISTEN..=PAIR).contains(&frame.op) {
            if matches!(frame.op, LISTEN | CONNECT) && !s.network.relay {
                s.client.networking_utils().init_relay_network_access();
                s.network.relay = true;
            }
            // SAFETY: the owner keeps the session and SDK loaded across this call.
            unsafe { sockets::call(sockets, frame, bytes) }
        } else {
            s.network.call(&s.client, frame, bytes)
        }
    })
    .unwrap_or(ERROR)
}
