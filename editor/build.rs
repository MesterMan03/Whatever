use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};

// Keep the searchable guide available in exported Studio builds without
// shipping the docs directory or maintaining a second list of pages.
fn bundle_scripting_guide() -> io::Result<()> {
    let index = "../docs/SCRIPTING.md";
    let directory = PathBuf::from("../docs/scripting");
    writeln!(io::stdout(), "cargo:rerun-if-changed={index}")?;
    writeln!(
        io::stdout(),
        "cargo:rerun-if-changed={}",
        directory.display()
    )?;
    let output = PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo build directory"));
    let mut guide = String::new();
    for line in fs::read_to_string(index)?.lines() {
        let Some((_, link)) = line.split_once("](scripting/") else {
            continue;
        };
        let Some((file, _)) = link.split_once(')') else {
            continue;
        };
        guide.push_str(&fs::read_to_string(directory.join(file))?);
        guide.push_str("\n\n");
    }
    fs::write(output.join("scripting.md"), guide)
}

fn main() -> std::io::Result<()> {
    bundle_scripting_guide()?;
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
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
