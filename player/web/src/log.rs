use std::io::{self, Write};
use web_sys::console;

#[derive(Default)]
struct Console;
impl Write for Console {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        console::log_1(&String::from_utf8_lossy(buf).trim_end().into());
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub fn init() {
    std::panic::set_hook(Box::new(|info| console::error_1(&info.to_string().into())));
    let _ = tracing_subscriber::fmt()
        .with_writer(Console::default)
        .with_ansi(false)
        .without_time()
        .try_init();
}
