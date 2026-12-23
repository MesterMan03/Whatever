//! Private ABI shared with the optional Steam library. Only scalar values
//! cross the boundary. Packet data is copied into caller-owned storage.
#[repr(C)]
#[derive(Default, Debug, Clone, Copy)]
pub struct Frame {
    pub op: u32,
    pub handle: u32,
    pub listener: u32,
    pub value: u32,
    pub id: u64,
    pub tag: u64,
    pub len: u32,
}
impl Frame {
    pub fn new(op: u32) -> Self {
        Self {
            op,
            ..Self::default()
        }
    }
}

pub const STATUS: u32 = 1;
pub const POLL: u32 = 2;
pub const CREATE: u32 = 3;
pub const JOIN: u32 = 4;
pub const LEAVE: u32 = 5;
pub const PUBLISH: u32 = 6;
pub const OWNER: u32 = 7;
pub const MEMBER: u32 = 8;
pub const INVITE: u32 = 9;
pub const LISTEN: u32 = 10;
pub const STOP: u32 = 11;
pub const CONNECT: u32 = 12;
pub const ACCEPT: u32 = 13;
pub const CLOSE: u32 = 14;
pub const SEND: u32 = 15;
pub const READ: u32 = 16;
pub const PAIR: u32 = 17;
pub const VOICE_RATE: u32 = 18;
pub const VOICE_START: u32 = 19;
pub const VOICE_STOP: u32 = 20;
pub const VOICE_READ: u32 = 21;
pub const VOICE_DECODE: u32 = 22;
pub const VOICE_ALLOWED: u32 = 23;
pub const CREATED: u32 = 32;
pub const JOINED: u32 = 33;
pub const REQUESTED: u32 = 34;
pub const STATE: u32 = 35;
pub const INVITED: u32 = 36;
pub const OK: i32 = 0;
pub const EMPTY: i32 = 1;
pub const BUSY: i32 = 2;
pub const ERROR: i32 = -1;
pub const MAX_MESSAGE: usize = 64 * 1024;
