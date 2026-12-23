use super::*;
use std::io::{Cursor, Read};
use zip::ZipArchive;

fn contents<R: Read + std::io::Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    zip.by_name(name)?.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[test]
fn web_export_is_a_browser_script_site_and_a_matching_root_zip() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "whatever-web-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    let temp = Stage(dir);
    let source = temp.0.join("game");
    let kit = temp.0.join("kit/web");
    let output = temp.0.join("build");
    let core = source.join("mods/core");
    fs::create_dir_all(&kit)?;
    for file in PLAYER {
        fs::write(kit.join(file), file)?;
    }
    fs::write(kit.join("private.txt"), b"development only")?;
    fs::create_dir_all(core.join("assets"))?;
    fs::create_dir_all(core.join("scripts"))?;
    fs::write(
        source.join("whatever.wproject"),
        r#"# Hand-written project
schema_version = 2
mods = ["mods/core"]
[build]
script_vm = "jsc-trusted"
"#,
    )?;
    fs::write(
        core.join("mod.toml"),
        r#"[mod]
name = "Web Test"
id = "core"
version = "1.0.0"
[game]
id = "web_test"
tick_rate = 30
[assets]
root = "assets"
[script]
entry = "scripts/index.ts"
"#,
    )?;
    fs::write(
        core.join("scripts/index.ts"),
        r#"export const example: number = 23;"#,
    )?;
    fs::write(core.join("assets/hello.txt"), b"hello")?;
    let mut project = Project::open(&source)?;
    let before = fs::read(&project.path)?;
    fs::write(kit.join("version.txt"), "0.0.0")?;
    assert!(runtime(Some(&kit), &mut |_| {}).is_err());
    assert_eq!(fs::read_to_string(kit.join("version.txt"))?, "0.0.0");
    fs::write(kit.join("version.txt"), env!("CARGO_PKG_VERSION"))?;
    assert_eq!(runtime(Some(&kit), &mut |_| {})?.0, kit.canonicalize()?);
    assert!(destination(&project, &kit, &core.join("site")).is_err());
    assert!(destination(&project, &kit, &source).is_err());
    assert!(destination(&project, &kit, &kit.join("site")).is_err());
    assert!(destination(&project, &kit, &temp.0).is_err());
    fs::create_dir(&output)?;
    fs::write(output.join("notes.txt"), "preserve")?;
    assert!(export(&project, Some(&kit), &output, |_| {}).is_err());
    assert_eq!(fs::read(output.join("notes.txt"))?, b"preserve");
    let output = temp.0.join("site-build");
    let kit_root = kit.parent().context("test kit")?;
    export(&project, Some(kit_root), &output, |_| {})?;
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(output.join("build.json"))?)?;
    assert_eq!(metadata["script_vm"], "browser");
    assert_eq!(metadata["upload"], "web_test-web.zip");
    let upload = output.join("web_test-web.zip");
    let mut site = ZipArchive::new(Cursor::new(fs::read(&upload)?))?;
    assert_eq!(site.len(), PLAYER.len() + 3);
    for name in PLAYER.iter().copied().chain([GAME, SCRIPTS, "icon.png"]) {
        assert_eq!(
            contents(&mut site, name)?,
            fs::read(output.join("site").join(name))?
        );
    }
    assert!(!output.join("site/private.txt").exists());
    let mut game = ZipArchive::new(Cursor::new(contents(&mut site, GAME)?))?;
    assert_eq!(contents(&mut game, "assets/core/hello.txt")?, b"hello");
    let data: serde_json::Value = serde_json::from_slice(&contents(&mut game, "web.json")?)?;
    assert_eq!(data["name"], "Web Test");
    assert_eq!(data["id"], "web_test");
    assert_eq!(data["version"], "1.0.0");
    assert_eq!(data["tick_rate"], 30.0);
    assert_eq!(data["mods"][0]["script"]["modules"]["scripts/index.ts"], "");
    let scripts = String::from_utf8(contents(&mut site, SCRIPTS)?)?;
    assert!(scripts.contains("System.register(") && scripts.contains("23"));
    assert!(!scripts.contains(": number"));
    assert!(site.by_name("guest.wasm").is_err());
    assert_eq!(fs::read(&project.path)?, before);
    let previous = fs::read(&upload)?;
    project.build.encrypt_packs = true;
    assert!(export(&project, Some(&kit), &output, |_| {}).is_err());
    project.build.encrypt_packs = false;
    fs::write(core.join("scripts/index.ts"), b"export const broken = ;")?;
    assert!(export(&project, Some(&kit), &output, |_| {}).is_err());
    assert_eq!(fs::read(&upload)?, previous);
    fs::write(core.join("scripts/index.ts"), b"export const value = 24;")?;
    export(&project, Some(&kit), &output, |_| {})?;
    assert_ne!(fs::read(upload)?, previous);
    project.build.target = whatever_engine::project::BuildTarget::Web;
    for n in 1..=2 {
        crate::build_game(&project, Some(kit_root), &output, |_| {})?;
        let metadata: serde_json::Value =
            serde_json::from_slice(&fs::read(output.join("build.json"))?)?;
        assert_eq!(metadata["build_number"], n);
        let mut game = ZipArchive::new(Cursor::new(fs::read(output.join("site").join(GAME))?))?;
        let data: serde_json::Value = serde_json::from_slice(&contents(&mut game, "web.json")?)?;
        assert_eq!(data["build_number"], n);
    }
    assert!(crate::build_game(&project, Some(kit_root), &source, |_| {}).is_err());
    let saved = Project::open(&source)?;
    assert!(fs::read_to_string(&saved.path)?.starts_with("# Hand-written project\n"));
    assert_eq!(saved.next_number(project.build.target)?, 3);
    assert_eq!(
        saved.next_number(whatever_engine::project::BuildTarget::Ios)?,
        1
    );
    assert_eq!(
        saved.build.script_vm,
        whatever_engine::project::ScriptVm::JscTrusted
    );
    Ok(())
}
