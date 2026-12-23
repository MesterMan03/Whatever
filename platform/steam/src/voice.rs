//! Steam Voice shares the live client's lock and versioned packet buffer.
use crate::socket_api::*;
use std::ptr::null_mut;
use steamworks::sys::{self, EFriendRelationship::*, EVoiceResult::*};

pub(super) fn call(f: &mut Frame, bytes: &mut [u8]) -> i32 {
    // SAFETY: the session guard keeps both Steam interfaces initialized. Lengths
    // are bounded by MAX_MESSAGE. Decode uses disjoint input/output regions.
    unsafe {
        let user = sys::SteamAPI_SteamUser_v023();
        if user.is_null() {
            return ERROR;
        }
        match f.op {
            VOICE_RATE => f.value = sys::SteamAPI_ISteamUser_GetVoiceOptimalSampleRate(user),
            VOICE_START => sys::SteamAPI_ISteamUser_StartVoiceRecording(user),
            VOICE_STOP => sys::SteamAPI_ISteamUser_StopVoiceRecording(user),
            VOICE_ALLOWED => {
                let friends = sys::SteamAPI_SteamFriends_v018();
                if friends.is_null()
                    || matches!(
                        sys::SteamAPI_ISteamFriends_GetFriendRelationship(friends, f.id),
                        k_EFriendRelationshipBlocked
                            | k_EFriendRelationshipIgnored
                            | k_EFriendRelationshipIgnoredFriend
                    )
                {
                    return ERROR;
                }
            }
            VOICE_READ => {
                let mut available = 0;
                match sys::SteamAPI_ISteamUser_GetAvailableVoice(
                    user,
                    &mut available,
                    null_mut(),
                    0,
                ) {
                    k_EVoiceResultNotRecording => return EMPTY,
                    k_EVoiceResultNoData => return BUSY,
                    k_EVoiceResultOK => {}
                    _ => return ERROR,
                }
                match sys::SteamAPI_ISteamUser_GetVoice(
                    user,
                    true,
                    bytes.as_mut_ptr().cast(),
                    bytes.len() as u32,
                    &mut f.len,
                    false,
                    null_mut(),
                    0,
                    null_mut(),
                    0,
                ) {
                    k_EVoiceResultNotRecording => return EMPTY,
                    k_EVoiceResultNoData => return BUSY,
                    k_EVoiceResultOK => {}
                    _ => return ERROR,
                }
            }
            VOICE_DECODE => {
                if f.len == 0
                    || f.len as usize >= bytes.len()
                    || !(11025..=48000).contains(&f.value)
                {
                    return ERROR;
                }
                let (input, output) = bytes.split_at_mut(f.len as usize);
                if sys::SteamAPI_ISteamUser_DecompressVoice(
                    user,
                    input.as_ptr().cast(),
                    f.len,
                    output.as_mut_ptr().cast(),
                    output.len() as u32,
                    &mut f.len,
                    f.value,
                ) != k_EVoiceResultOK
                {
                    return ERROR;
                }
            }
            _ => return ERROR,
        }
    }
    OK
}
