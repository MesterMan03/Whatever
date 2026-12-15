use std::{
    io::{BufWriter, Sink},
    sync::{Arc, Mutex},
};

pub type SharedLogWriter = Arc<Mutex<BufWriter<Sink>>>;

pub fn strip_ansi(s: &str) -> String {
    s.to_owned()
}
