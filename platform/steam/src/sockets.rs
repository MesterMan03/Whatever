//! Narrow flat-API surface for SteamNetworkingSockets012/013. steamworks-rs
//! 0.13.1 imports a fixed v012 getter that is absent from the 1.65 DLL. The
//! host resolves the matching interface and lends it only during each call.
use crate::socket_api::*;
use std::{ffi::c_void, ptr};
use steamworks::{
    Callback,
    networking_types::{NetworkingConfigEntry, NetworkingConfigValue},
    sys::{self, EResult},
};

pub struct Change(pub Frame);
// SAFETY: this is the documented status callback in both SDKs. Copy just the
// handle, state and identity while the Steam callback buffer is valid.
unsafe impl Callback for Change {
    const ID: i32 = sys::SteamNetConnectionStatusChangedCallback_t_k_iCallback as i32;
    unsafe fn from_raw(raw: *mut c_void) -> Self {
        let change = raw.cast::<sys::SteamNetConnectionStatusChangedCallback_t>();
        // SAFETY: the manual-dispatch buffer has the layout registered above.
        // Steam's Unix headers use packed structs, so don't borrow fields.
        unsafe {
            let mut identity = ptr::addr_of!((*change).m_info.m_identityRemote).read_unaligned();
            Self(Frame {
                op: STATE,
                handle: ptr::addr_of!((*change).m_hConn).read_unaligned(),
                listener: ptr::addr_of!((*change).m_info.m_hListenSocket).read_unaligned(),
                value: ptr::addr_of!((*change).m_info.m_eState)
                    .cast::<u32>()
                    .read_unaligned(),
                id: sys::SteamAPI_SteamNetworkingIdentity_GetSteamID64(&mut identity),
                ..Frame::default()
            })
        }
    }
}

fn options() -> [sys::SteamNetworkingConfigValue_t; 2] {
    [
        NetworkingConfigEntry::new_int32(NetworkingConfigValue::SendBufferSize, 2 * 1024 * 1024)
            .into(),
        NetworkingConfigEntry::new_int32(NetworkingConfigValue::SendRateMax, 8 * 1024 * 1024)
            .into(),
    ]
}
fn ok(b: bool) -> i32 {
    if b { OK } else { ERROR }
}

/// SAFETY: sockets must come from the same live SDK instance as the flat API.
pub unsafe fn call(s: *mut sys::ISteamNetworkingSockets, f: &mut Frame, data: &mut [u8]) -> i32 {
    // SAFETY: Steam copies options and outgoing data before returning. All
    // output pointers below point to local storage for this call only.
    unsafe {
        match f.op {
            LISTEN => {
                let opts = options();
                f.listener = sys::SteamAPI_ISteamNetworkingSockets_CreateListenSocketP2P(
                    s,
                    f.value as i32,
                    opts.len() as i32,
                    opts.as_ptr(),
                );
                ok(f.listener != 0)
            }
            STOP => ok(sys::SteamAPI_ISteamNetworkingSockets_CloseListenSocket(
                s, f.listener,
            )),
            CONNECT => {
                let opts = options();
                let mut id = std::mem::MaybeUninit::uninit();
                sys::SteamAPI_SteamNetworkingIdentity_Clear(id.as_mut_ptr());
                sys::SteamAPI_SteamNetworkingIdentity_SetSteamID64(id.as_mut_ptr(), f.id);
                f.handle = sys::SteamAPI_ISteamNetworkingSockets_ConnectP2P(
                    s,
                    id.as_ptr(),
                    f.value as i32,
                    opts.len() as i32,
                    opts.as_ptr(),
                );
                ok(f.handle != 0)
            }
            ACCEPT => ok(
                sys::SteamAPI_ISteamNetworkingSockets_AcceptConnection(s, f.handle)
                    == EResult::k_EResultOK,
            ),
            CLOSE => ok(sys::SteamAPI_ISteamNetworkingSockets_CloseConnection(
                s,
                f.handle,
                1000,
                c"session ended".as_ptr(),
                false,
            )),
            SEND => {
                let n = f.len as usize;
                if n == 0 || n > data.len() || n > MAX_MESSAGE {
                    return ERROR;
                }
                let flags = if f.value == 2 {
                    sys::k_nSteamNetworkingSend_UnreliableNoDelay
                } else if f.value == 0 {
                    sys::k_nSteamNetworkingSend_ReliableNoNagle
                } else {
                    sys::k_nSteamNetworkingSend_UnreliableNoNagle
                };
                match sys::SteamAPI_ISteamNetworkingSockets_SendMessageToConnection(
                    s,
                    f.handle,
                    data.as_ptr().cast(),
                    f.len,
                    flags,
                    ptr::null_mut(),
                ) {
                    EResult::k_EResultOK => OK,
                    EResult::k_EResultLimitExceeded => BUSY,
                    _ => ERROR,
                }
            }
            READ => {
                let mut msg = ptr::null_mut();
                let count = sys::SteamAPI_ISteamNetworkingSockets_ReceiveMessagesOnConnection(
                    s, f.handle, &mut msg, 1,
                );
                if count == 0 {
                    return EMPTY;
                }
                if count != 1 || msg.is_null() {
                    return ERROR;
                }
                let n = (*msg).m_cbSize as usize;
                let source = (*msg).m_pData.cast::<u8>();
                let valid = n > 0 && n <= data.len() && n <= MAX_MESSAGE && !source.is_null();
                if valid {
                    ptr::copy_nonoverlapping(source, data.as_mut_ptr(), n);
                    f.len = n as u32;
                    f.value =
                        u32::from((*msg).m_nFlags & sys::k_nSteamNetworkingSend_Reliable == 0);
                }
                // Release every message, including invalid or oversized ones.
                sys::SteamAPI_SteamNetworkingMessage_t_Release(msg);
                ok(valid)
            }
            PAIR => ok(sys::SteamAPI_ISteamNetworkingSockets_CreateSocketPair(
                s,
                &mut f.handle,
                &mut f.listener,
                true,
                ptr::null(),
                ptr::null(),
            )),
            _ => ERROR,
        }
    }
}
