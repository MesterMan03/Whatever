//! The simulation never calls AppKit or UIKit or waits for GameKit. Swift owns authentication,
//! drains commands at display boundaries and filters callbacks by account generation.
use super::{Op, Provider, Reply};
use std::{
    collections::{HashMap, VecDeque},
    ffi::{CStr, c_char},
    sync::{LazyLock, Mutex},
};

pub struct GameCenter;

#[cfg(target_os = "macos")]
impl GameCenter {
    /// Only Xcode exports with Game Center enabled embed this signed host.
    /// Keep it resident for the lifetime of the main run loop and its callbacks.
    pub fn from_bundle() -> anyhow::Result<Option<Self>> {
        use anyhow::Context;
        use libloading::Library;
        use std::sync::OnceLock;
        type Start = unsafe extern "C" fn(
            extern "C" fn(bool),
            extern "C" fn(bool),
            unsafe extern "C" fn(*const c_char, bool, bool),
            unsafe extern "C" fn(*mut u8, usize, *mut i32) -> u8,
        );
        static HOST: OnceLock<Result<Library, String>> = OnceLock::new();
        let executable = std::env::current_exe()?;
        let Some(mac) = executable
            .parent()
            .filter(|p| p.ends_with("Contents/MacOS"))
        else {
            return Ok(None);
        };
        let path = mac
            .parent()
            .context("missing app contents")?
            .join("Frameworks/libWhateverGameCenter.dylib");
        HOST.get_or_init(|| {
            // SAFETY: only load the fixed host inside the player's signed bundle.
            // Its Swift entry point receives these four process-lifetime C functions.
            unsafe {
                let library = Library::new(path).map_err(|e| e.to_string())?;
                let start = library
                    .get::<Start>(b"whatever_gc_start")
                    .map_err(|e| e.to_string())?;
                start(
                    whatever_gc_auth,
                    whatever_gc_loaded,
                    whatever_gc_result,
                    whatever_gc_next,
                );
                Ok(library)
            }
        })
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error}"))?;
        Ok(Some(Self))
    }
}

struct State {
    status: Reply,
    // Loading or failing to load the initial snapshot needn't block reporting.
    missing: Reply,
    achievements: HashMap<String, Reply>,
    scores: HashMap<String, Reply>,
    queue: VecDeque<(Op, String, i32)>,
}
static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| Mutex::new(State::new(Reply::Loading)));

impl State {
    fn new(status: Reply) -> Self {
        Self {
            status,
            missing: Reply::Loading,
            achievements: HashMap::new(),
            scores: HashMap::new(),
            queue: VecDeque::new(),
        }
    }

    fn call(&mut self, op: Op, id: &str, value: i64) -> Reply {
        if op == Op::Status {
            return self.status;
        }
        if self.status != Reply::Ready {
            return if op == Op::Achievement && self.status == Reply::Loading {
                Reply::Loading
            } else {
                Reply::Unavailable
            };
        }
        let achievement = self.achievements.get(id).copied().unwrap_or(self.missing);
        let score = self.scores.get(id).copied().unwrap_or(Reply::Idle);
        match op {
            Op::Achievement => return achievement,
            Op::Submission => return score,
            Op::Unlock if matches!(achievement, Reply::Pending | Reply::Unlocked) => {
                return Reply::Accepted;
            }
            Op::Submit if self.scores.values().any(|v| *v == Reply::Pending) => {
                return Reply::Unavailable;
            }
            Op::AccessPoint => self.queue.retain(|(op, _, _)| *op != Op::AccessPoint),
            Op::Unlock | Op::Submit | Op::Dashboard | Op::ShowAchievements => {}
            _ => return Reply::Unavailable,
        }
        let Ok(value) = i32::try_from(value) else {
            return Reply::Unavailable;
        };
        if self.queue.len() >= 64 || id.len() > 127 {
            return Reply::Unavailable;
        }
        if op == Op::Unlock {
            self.achievements.insert(id.into(), Reply::Pending);
        }
        if op == Op::Submit {
            self.scores.insert(id.into(), Reply::Pending);
        }
        self.queue.push_back((op, id.to_owned(), value));
        Reply::Accepted
    }

    fn finished(&mut self, id: &str, board: bool, success: bool) {
        if board {
            self.scores.insert(
                id.into(),
                if success {
                    Reply::Submitted
                } else {
                    Reply::Failed
                },
            );
        } else if self.achievements.get(id) != Some(&Reply::Unlocked) {
            self.achievements.insert(
                id.into(),
                if success {
                    Reply::Unlocked
                } else {
                    Reply::Failed
                },
            );
        }
    }
}

impl Provider for GameCenter {
    fn call(&mut self, op: Op, id: &str, value: i64) -> Reply {
        STATE
            .lock()
            .map_or(Reply::Unavailable, |mut state| state.call(op, id, value))
    }
}

#[unsafe(no_mangle)]
extern "C" fn whatever_gc_auth(signed_in: bool) {
    if let Ok(mut state) = STATE.lock() {
        *state = State::new(if signed_in {
            Reply::Ready
        } else {
            Reply::SignedOut
        });
    }
}
#[unsafe(no_mangle)]
extern "C" fn whatever_gc_loaded(success: bool) {
    if let Ok(mut state) = STATE.lock() {
        state.missing = if success {
            Reply::Locked
        } else {
            Reply::Failed
        };
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_gc_result(name: *const c_char, board: bool, success: bool) {
    // SAFETY: Swift provides a temporary, NUL-terminated UTF-8 identifier.
    if !name.is_null()
        && let Ok(id) = unsafe { CStr::from_ptr(name) }.to_str()
        && let Ok(mut state) = STATE.lock()
        && state.status == Reply::Ready
    {
        state.finished(id, board, success);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_gc_next(buffer: *mut u8, capacity: usize, value: *mut i32) -> u8 {
    if buffer.is_null() || value.is_null() || capacity < 128 {
        return 0;
    }
    let Ok(mut state) = STATE.lock() else {
        return 0;
    };
    let Some((op, id, arg)) = state.queue.pop_front() else {
        return 0;
    };
    // SAFETY: the display thread supplies a writable buffer and score. All
    // queued strings are bounded to 127 bytes above, plus their terminator.
    unsafe {
        std::ptr::copy_nonoverlapping(id.as_ptr(), buffer, id.len());
        *buffer.add(id.len()) = 0;
        *value = arg;
    }
    match op {
        Op::Unlock => 1,
        Op::Submit => 2,
        Op::ShowAchievements => 3,
        Op::Dashboard => 4,
        Op::AccessPoint => 5,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authentication_snapshot_and_queued_reports_do_not_cross_accounts() {
        let mut service = GameCenter;
        assert_eq!(service.call(Op::Status, "", 0), Reply::Loading);
        assert_eq!(service.call(Op::Unlock, "win", 0), Reply::Unavailable);
        whatever_gc_auth(true);
        assert_eq!(service.call(Op::Achievement, "win", 0), Reply::Loading);
        whatever_gc_loaded(true);
        assert_eq!(service.call(Op::Achievement, "win", 0), Reply::Locked);
        for _ in 0..2 {
            assert_eq!(service.call(Op::Unlock, "win", 0), Reply::Accepted);
        }
        let mut buf = [0; 128];
        let mut value = 0;
        let next = |buf: &mut [u8], value: &mut i32| unsafe {
            whatever_gc_next(buf.as_mut_ptr(), buf.len(), value)
        };
        assert_eq!(next(&mut buf, &mut value), 1);
        assert_eq!(&buf[..4], b"win\0");
        assert_eq!(next(&mut buf, &mut value), 0);
        unsafe { whatever_gc_result(c"win".as_ptr(), false, true) };
        assert_eq!(service.call(Op::Achievement, "win", 0), Reply::Unlocked);
        assert_eq!(service.call(Op::Submit, "lap", -10), Reply::Accepted);
        assert_eq!(service.call(Op::Submit, "lap", 8), Reply::Unavailable);
        assert_eq!(next(&mut buf, &mut value), 2);
        assert_eq!(value, -10);
        unsafe { whatever_gc_result(c"lap".as_ptr(), true, false) };
        assert_eq!(service.call(Op::Submission, "lap", 0), Reply::Failed);
        service.call(Op::Submit, "lap", 5);
        whatever_gc_auth(false);
        assert_eq!(next(&mut buf, &mut value), 0);
        whatever_gc_auth(true);
        whatever_gc_loaded(true);
        assert_eq!(service.call(Op::Achievement, "win", 0), Reply::Locked);
        assert_eq!(service.call(Op::Submission, "lap", 0), Reply::Idle);
    }
}
