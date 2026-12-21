use crate::protocol::{Op, Reply};
use std::{
    collections::{HashMap, VecDeque},
    ffi::{CStr, c_char},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};
use steamworks::{CallbackResult, Client, Leaderboard, UploadScoreMethod};

pub(crate) static SESSION: Mutex<Option<Session>> = Mutex::new(None);

// SAFETY: the player passes a live NUL-terminated string for this call only.
// A versioned symbol keeps the C ABI private and independent of Rust's layout.
#[unsafe(no_mangle)]
unsafe extern "C" fn whatever_steam_v1(op: Op, id: *const c_char, arg: i64) -> Reply {
    std::panic::catch_unwind(|| {
        let Ok(mut session) = SESSION.lock() else {
            return Reply::Unavailable;
        };
        match op {
            Op::Init => {
                if session.is_some() {
                    return Reply::Unavailable;
                }
                // Use the Steam launch environment. Never override an active app
                // or mutate process-wide environment variables from a worker.
                let Ok(client) = Client::init() else {
                    return Reply::Unavailable;
                };
                // The caller verifies the App ID through the SDK's own
                // version of SteamUtils before exposing the session.
                *session = Some(Session::new(client, arg as u32));
                Reply::Ready
            }
            Op::Shutdown => {
                if let Some(mut active) = session.take() {
                    active.flush();
                }
                Reply::Accepted
            }
            _ => {
                let Some(session) = session.as_mut() else {
                    return Reply::Unavailable;
                };
                let Ok(id) = (unsafe { CStr::from_ptr(id) }).to_str() else {
                    return Reply::Unavailable;
                };
                session.call(op, id, arg)
            }
        }
    })
    .unwrap_or(Reply::Unavailable)
}

enum Event {
    Found(u64, Option<Leaderboard>),
    Uploaded(u64, bool),
}
struct Score {
    token: u64,
    name: String,
    value: i32,
    start: Instant,
}
pub(crate) struct Session {
    pub(crate) network: crate::networking::Hub,
    pub(crate) client: Client,
    app_id: u32,
    // SetAchievement changes the local cache immediately. Keep our own state
    // until UserStatsStored confirms this batch or reports an error.
    achievements: HashMap<String, Reply>,
    queued: Vec<String>,
    storing: Vec<String>,
    scores: HashMap<String, Reply>,
    active: Option<Score>,
    uploads: VecDeque<Instant>,
    serial: u64,
    tx: mpsc::Sender<Event>,
    rx: mpsc::Receiver<Event>,
}

impl Session {
    fn new(client: Client, app_id: u32) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            network: crate::networking::Hub::new(&client),
            client,
            app_id,
            tx,
            rx,
            achievements: HashMap::new(),
            queued: vec![],
            storing: vec![],
            scores: HashMap::new(),
            active: None,
            uploads: VecDeque::new(),
            serial: 0,
        }
    }

    fn call(&mut self, op: Op, id: &str, arg: i64) -> Reply {
        match op {
            Op::Pump => {
                self.pump();
                Reply::Accepted
            }
            Op::Status => Reply::Ready,
            Op::Achievement => self.achievement(id),
            Op::Unlock => {
                match self.achievement(id) {
                    Reply::Unlocked | Reply::Pending => return Reply::Accepted,
                    Reply::Unavailable => return Reply::Unavailable,
                    _ => {}
                }
                self.queued.push(id.into());
                self.achievements.insert(id.into(), Reply::Pending);
                Reply::Accepted
            }
            Op::Submit => self.submit(id, arg),
            Op::Submission => self.scores.get(id).copied().unwrap_or(Reply::Idle),
            Op::ShowAchievements | Op::Friends | Op::Community => {
                self.client.friends().activate_game_overlay(match op {
                    Op::Friends => "Friends",
                    Op::Community => "Community",
                    _ => "Achievements",
                });
                Reply::Accepted
            }
            _ => Reply::Unavailable,
        }
    }

    fn achievement(&self, id: &str) -> Reply {
        // Current SDKs synchronize stats before launch. A failed read can also
        // mean an unpublished or misspelled API name, never assume it's locked.
        self.achievements.get(id).copied().unwrap_or_else(|| {
            match self.client.user_stats().achievement(id).get() {
                Ok(true) => Reply::Unlocked,
                Ok(false) => Reply::Locked,
                Err(()) => Reply::Unavailable,
            }
        })
    }

    fn flush(&mut self) {
        if self.queued.is_empty() {
            return;
        }
        let stats = self.client.user_stats();
        for name in self.queued.drain(..) {
            if stats.achievement(&name).set().is_ok() {
                self.storing.push(name);
            } else {
                self.achievements.insert(name, Reply::Failed);
            }
        }
        if !self.storing.is_empty() && stats.store_stats().is_err() {
            self.stored(false);
        }
    }

    fn stored(&mut self, success: bool) {
        for name in self.storing.drain(..) {
            self.achievements.insert(
                name,
                if success {
                    Reply::Unlocked
                } else {
                    Reply::Failed
                },
            );
        }
    }

    fn submit(&mut self, id: &str, arg: i64) -> Reply {
        let Ok(value) = i32::try_from(arg) else {
            return Reply::Unavailable;
        };
        // Steam allows one outstanding upload and ten per ten-minute window.
        self.uploads
            .retain(|t| t.elapsed() < Duration::from_secs(600));
        if self.active.is_some() || self.uploads.len() >= 10 {
            return Reply::Unavailable;
        }
        self.serial += 1;
        let token = self.serial;
        self.active = Some(Score {
            token,
            value,
            name: id.into(),
            start: Instant::now(),
        });
        self.scores.insert(id.into(), Reply::Pending);
        let tx = self.tx.clone();
        self.client
            .user_stats()
            .find_leaderboard(id, move |result| {
                let _ = tx.send(Event::Found(token, result.ok().flatten()));
            });
        Reply::Accepted
    }

    fn finish_score(&mut self, success: bool) {
        if let Some(score) = self.active.take() {
            self.scores.insert(
                score.name,
                if success {
                    Reply::Submitted
                } else {
                    Reply::Failed
                },
            );
        }
    }

    fn pump(&mut self) {
        let mut stored = None;
        self.client.process_callbacks(|event| {
            if let CallbackResult::UserStatsStored(result) = event
                && result.game_id.app_id().0 == self.app_id
            {
                stored = Some(result.result.is_ok());
            }
        });
        if let Some(ok) = stored {
            self.stored(ok);
        }
        if self.storing.is_empty() {
            self.flush();
        }

        // Registering a second call result inside a steamworks-rs callback
        // would re-enter its callback registry lock. Drain after dispatch.
        while let Ok(event) = self.rx.try_recv() {
            let Some(score) = &self.active else { continue };
            match event {
                Event::Found(token, board) if token == score.token => {
                    let Some(board) = board else {
                        self.finish_score(false);
                        continue;
                    };
                    let tx = self.tx.clone();
                    self.uploads.push_back(Instant::now());
                    self.client.user_stats().upload_leaderboard_score(
                        &board,
                        UploadScoreMethod::KeepBest,
                        score.value,
                        &[],
                        move |result| {
                            let _ = tx.send(Event::Uploaded(token, matches!(result, Ok(Some(_)))));
                        },
                    );
                }
                Event::Uploaded(token, ok) if token == score.token => self.finish_score(ok),
                _ => {}
            }
        }
        if self
            .active
            .as_ref()
            .is_some_and(|s| s.start.elapsed() > Duration::from_secs(60))
        {
            self.finish_score(false);
        }
    }
}
