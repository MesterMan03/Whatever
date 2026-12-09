fn main() -> std::io::Result<()> {
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        use std::io::Write;
        writeln!(
            std::io::stdout(),
            "cargo:rerun-if-changed=windows/editor.ico"
        )?;
        winresource::WindowsResource::new()
            .set_icon("windows/editor.ico")
            .set("FileDescription", "Whatever Editor")
            .set("ProductName", "Whatever Editor")
            .set("CompanyName", "Whatever Engine")
            .compile()?;
    }
    Ok(())
}
