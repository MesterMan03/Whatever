fn main() -> std::io::Result<()> {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        use std::io::Write;
        const ICON: &str = "../editor/windows/editor.ico";
        writeln!(std::io::stdout(), "cargo:rerun-if-changed={ICON}")?;
        winresource::WindowsResource::new()
            .set_icon(ICON)
            .set("FileDescription", "Whatever Player")
            .compile()?;
    }
    Ok(())
}
