use super::*;
use crate::{
    runtime::RuntimeMode,
    vfs::{Vfs, VfsPath},
};

struct Fixture(std::path::PathBuf);

#[test]
fn desktop_script_cache_is_optional_and_respects_encryption() -> anyhow::Result<()> {
    let fixture = Fixture::new();
    let mut project = create_project(
        &fixture.0.join("game"),
        "cached_game",
        "Script cache",
        &crate::development_root().join("engine/resources/core"),
    )?;
    let destination = fixture.0.join("packed");
    let cache = destination.join("script-cache/core.wsc");
    project.build.encrypt_packs = true;
    crate::packing::bake_script_cache(&project, &destination)?;
    assert!(!cache.exists());
    project.build.encrypt_packs = false;
    crate::packing::pack_project_options(&project, &destination, true)?;
    assert!(cache.is_file());
    let packed = Project::open(&destination.join("whatever.wproject"))?;
    let (registry, _) = packed.registry(RuntimeMode::Client)?;
    let original = crate::script::compile_with_packs(&registry, "core", false, None)?;
    assert!(!original.modules.is_empty());
    std::fs::write(&cache, b"stale cache")?;
    let fallback = crate::script::compile_with_packs(&registry, "core", false, None)?;
    assert_eq!(original.modules, fallback.modules);
    Ok(())
}

#[test]
fn packed_core_launches_without_the_optional_project() -> anyhow::Result<()> {
    let dir = Fixture::new();
    let source = create_project(
        &dir.0.join("game"),
        "packed_game",
        "Packed Game",
        &crate::development_root().join("engine/resources/core"),
    )?;
    let out = dir.0.join("packed");
    crate::packing::pack_project(&source, &out)?;
    std::fs::remove_file(out.join("whatever.wproject"))?;
    for mods in [None, Some(out.join("mods"))] {
        let options = crate::runtime::LaunchOptions {
            mods,
            ..Default::default()
        };
        let log = std::fs::File::create(dir.0.join("packed.log"))?;
        let game = crate::runtime::LoadedGame::load(
            &options,
            &crate::debug::DebugConfig::from_args(&[]),
            &out,
            std::sync::Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
        )?;
        assert_eq!(game.meta.game, source.game);
        assert!(
            game.vfs
                .exists(&VfsPath::parse("core://scenes/main.wscene").expect("scene URI"))
        );
        assert_eq!(game.registry.build_number, None);
    }
    Ok(())
}

#[test]
fn game_export_ignores_any_project_file() -> anyhow::Result<()> {
    let dir = Fixture::new();
    let mut source = create_project(
        &dir.0.join("game"),
        "standalone",
        "Standalone",
        &crate::development_root().join("engine/resources/core"),
    )?;
    source.build.number = Some(27);
    source.build.target = BuildTarget::Windows;
    source.platform.discord.application_id = "123456789012345678".into();
    let out = dir.0.join("installed");
    crate::packing::pack_game_content(&source, &out)?;
    let path = out.join("whatever.wproject");
    assert!(!path.exists());
    let reopened = Project::open(&out)?;
    assert_eq!(reopened.build_number(), 27);
    assert!(reopened.build.packed);
    for contents in [
        None,
        Some("bad [toml"),
        Some("schema_version=2\nmods=['../other']"),
    ] {
        if let Some(text) = contents {
            std::fs::write(&path, text)?;
        }
        for project in [None, Some(out.clone()), Some(path.clone())] {
            let options = crate::runtime::LaunchOptions {
                project,
                ..Default::default()
            };
            let log = std::fs::File::create(dir.0.join("installed.log"))?;
            let game = crate::runtime::LoadedGame::load(
                &options,
                &crate::debug::DebugConfig::from_args(&[]),
                &out,
                std::sync::Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(log))),
            )?;
            assert_eq!(game.meta.game, source.game);
            assert_eq!(game.registry.build_number, Some(27));
            assert_eq!(
                game.platform.discord.application_id,
                source.platform.discord.application_id
            );
            assert!(
                game.vfs
                    .exists(&VfsPath::parse("core://scenes/main.wscene").expect("scene"))
            );
        }
    }
    Ok(())
}

#[test]
fn prerelease_game_creates_a_compatible_mod_workspace() -> anyhow::Result<()> {
    let dir = Fixture::new();
    let mut game = create_project(
        &dir.0.join("source"),
        "preview",
        "Preview",
        &crate::development_root().join("engine/resources/core"),
    )?;
    let manifest = dir.0.join("source/mods/core/mod.toml");
    let mut core: toml::Value = toml::from_str(&std::fs::read_to_string(&manifest)?)?;
    core["mod"]["version"] = toml::Value::String("1.0.0-rc.2".into());
    std::fs::write(&manifest, toml::to_string(&core)?)?;
    game.refresh_game()?;
    let addon = dir.0.join("addon");
    crate::packing::ModProject::create(&addon, "addon", "Addon", Some(&game))?;
    let (registry, _) = game.registry_with_mod(RuntimeMode::Client, Some(&addon))?;
    assert!(registry.get("addon").is_some());
    Ok(())
}

#[test]
fn selected_mode_validates_only_its_own_mods_and_entry() -> anyhow::Result<()> {
    let fixture = Fixture::new();
    let project = create_project(
        &fixture.0.join("game"),
        "sample_game",
        "Mode selection",
        &crate::development_root().join("engine/resources/core"),
    )?;
    let path = fixture.0.join("game/mods/core/mod.toml");
    for (enabled, disabled) in [
        (RuntimeMode::Client, RuntimeMode::Server),
        (RuntimeMode::Server, RuntimeMode::Client),
    ] {
        let manifest = format!(
            "[game]\nid='sample_game'\n[mod]\nid='core'\nname='Mode selection'\nversion='0.1.0'\nsides=['{enabled}']\n[assets]\nroot='assets'\n[script]\n{disabled}='scripts/missing.ts'\n"
        );
        std::fs::write(&path, &manifest)?;
        assert_eq!(project.modes()?, [enabled]);
        project.editing_registry()?;
        project.validate_mode(enabled)?;
        project.validate()?;
        project.for_build()?;
        assert!(project.validate_mode(disabled).is_err());
        std::fs::write(&path, manifest.replace(&format!("sides=['{enabled}']"), ""))?;
        project.validate_mode(enabled)?;
        assert!(project.validate_mode(disabled).is_err());
        assert!(project.validate().is_err());
    }
    Ok(())
}

#[test]
fn build_target_is_accepted_from_legacy_files_but_never_serialized() -> anyhow::Result<()> {
    let mut settings: BuildSettings =
        toml::from_str("target = 'android'\nscript_vm = 'jsc-trusted'")?;
    assert_eq!(settings.target, BuildTarget::Android);
    for target in BuildTarget::ALL {
        settings.target = target;
        let saved = toml::to_string(&settings)?;
        assert!(!saved.contains("target"));
        let loaded: BuildSettings = toml::from_str(&saved)?;
        assert_eq!(loaded.target, BuildTarget::Desktop);
        assert_eq!(loaded.script_vm, ScriptVm::JscTrusted);
    }
    Ok(())
}

#[test]
fn script_vm_defaults_and_roundtrips_without_changing_old_projects() -> anyhow::Result<()> {
    let mut settings: BuildSettings = toml::from_str("")?;
    assert_eq!(settings.script_vm, ScriptVm::Wasm);
    assert!(!toml::to_string(&settings)?.contains("script_vm"));
    settings.script_vm = "jsc-trusted".parse()?;
    let saved = toml::to_string(&settings)?;
    assert!(saved.contains("script_vm = \"jsc-trusted\""));
    assert_eq!(
        toml::from_str::<BuildSettings>(&saved)?.script_vm,
        ScriptVm::JscTrusted
    );
    assert!(toml::from_str::<BuildSettings>("script_vm = 'unknown'").is_err());
    assert!("unknown".parse::<ScriptVm>().is_err());
    Ok(())
}

#[test]
fn jsc_payload_is_complete_and_allowlisted() -> anyhow::Result<()> {
    let root = Fixture::new();
    let source = root.0.join("kit");
    let output = root.0.join("output");
    std::fs::create_dir_all(source.join("jsc"))?;
    std::fs::write(source.join("jsc/extra.dll"), "other")?;
    assert!(installation::stage_jsc(&source, &output).is_err());
    for name in installation::JSC_LIBRARIES {
        std::fs::write(source.join("jsc").join(name), name)?;
    }
    installation::stage_jsc(&source, &output)?;
    assert_eq!(
        std::fs::read_dir(output.join("jsc"))?.count(),
        installation::JSC_LIBRARIES.len() + 1
    );
    assert!(output.join("jsc/JSC-LICENSES.txt").is_file());
    assert!(!output.join("jsc/extra.dll").exists());
    Ok(())
}
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "whatever-project-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        std::fs::create_dir(&path).expect("fixture");
        Self(path)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn project_roundtrips_mod_roots_and_keeps_invalid_additions_off_disk() {
    let fixture = Fixture::new();
    let mut project = create_project(
        &fixture.0.join("game"),
        "sample_game",
        "A \"quoted\" game",
        &crate::development_root().join("engine/resources/core"),
    )
    .expect("project");
    let external = create_mod(
        &fixture.0.join("external"),
        &ModOptions::new("external", "External mod"),
    )
    .expect("mod");
    project.add_mod(&external).expect("add external");
    let reopened = Project::open(&project.path).expect("open");
    assert!(!fixture.0.join("game/mods/core/meta.toml").exists());
    assert_eq!(reopened.game.id, "sample_game");
    assert_eq!(reopened.game.version, "0.1.0");
    assert_eq!(reopened.game.name, "A \"quoted\" game");
    assert!(reopened.roots().expect("roots").contains(&external));
    let saved = std::fs::read_to_string(&project.path).expect("saved");
    assert!(project.add_mod(&external).is_err());
    assert_eq!(
        std::fs::read_to_string(&project.path).expect("unchanged"),
        saved
    );
    assert!(
        create_project(
            &fixture.0.join("game"),
            "other",
            "Other",
            &crate::development_root().join("engine/resources/core")
        )
        .is_err()
    );
}

#[test]
fn folder_mounts_preserve_legacy_assets_and_validate_scene_files() {
    let fixture = Fixture::new();
    let project = create_project(
        &fixture.0.join("game"),
        "sample",
        "Sample",
        &crate::development_root().join("engine/resources/core"),
    )
    .expect("project");
    let root = fixture.0.join("game/mods/core");
    std::fs::write(root.join("assets/original.txt"), "asset").expect("asset");
    std::fs::create_dir(root.join("data")).expect("data");
    std::fs::write(root.join("data/value.json"), "{}").expect("data");
    let mut manifest = std::fs::read_to_string(root.join("mod.toml")).expect("manifest");
    manifest.push_str("\n[mounts]\ndata = 'data'\n");
    std::fs::write(root.join("mod.toml"), manifest).expect("mount");
    let (_, vfs) = project.registry(RuntimeMode::Server).expect("registry");
    for path in [
        "core://original.txt",
        "core://scenes/main.wscene",
        "core://data/value.json",
    ] {
        assert!(vfs.exists(&VfsPath::parse(path).expect("path")), "{path}");
    }
    let listed = vfs.list("core", "").expect("list");
    assert!(listed.contains(&"scenes/main.wscene".to_owned()));
    assert!(listed.contains(&"data/value.json".to_owned()));
    assert!(!vfs.exists(&VfsPath::parse("core://scenes/../mod.toml").expect("path")));
    std::fs::write(
        root.join("scenes/bad.wscene"),
        "{\"version\":2,\"entities\":[]}",
    )
    .expect("bad scene");
    assert!(project.validate().is_err());
}

#[test]
fn build_exclusions_preserve_development_and_reject_broken_dependencies() {
    let fixture = Fixture::new();
    let mut project = create_project(
        &fixture.0.join("game"),
        "sample",
        "Sample",
        &crate::development_root().join("engine/resources/core"),
    )
    .expect("project");
    let tools = create_mod(
        &fixture.0.join("dev_tools"),
        &ModOptions::new("dev_tools", "Development tools"),
    )
    .expect("tools");
    project.add_mod(&tools).expect("add tools");
    project.build.exclude_mods = vec!["dev_tools".into()];
    let built = project.for_build().expect("filtered build");
    assert_eq!(project.mods.len(), 2);
    assert_eq!(built.mods.len(), 1);
    assert!(built.build.exclude_mods.is_empty());
    project.build.exclude_mods = vec!["core".into()];
    assert!(project.for_build().is_err());
    project.build.exclude_mods = vec!["unknown".into()];
    assert!(project.for_build().is_err());
    let path = fixture.0.join("game/mods/core/mod.toml");
    let mut manifest: toml::Value =
        toml::from_str(&std::fs::read_to_string(&path).expect("manifest")).expect("parse");
    manifest["dependencies"]
        .as_table_mut()
        .expect("dependencies")
        .insert("dev_tools".into(), toml::Value::String("*".into()));
    std::fs::write(path, toml::to_string(&manifest).expect("serialize")).expect("write");
    project.build.exclude_mods = vec!["dev_tools".into()];
    assert!(project.for_build().is_err());
}

#[test]
fn project_identity_mod_sides_and_startup_dependencies_are_explicit() {
    let fixture = Fixture::new();
    let mut project = create_project(
        &fixture.0.join("game"),
        "sample",
        "Sample",
        &crate::development_root().join("engine/resources/core"),
    )
    .expect("project");
    let extra = create_mod(
        &fixture.0.join("client_mod"),
        &ModOptions::new("client_mod", "Client mod"),
    )
    .expect("mod");
    project.add_mod(&extra).expect("add");
    let manifest = std::fs::read_to_string(extra.join("mod.toml")).expect("manifest");
    std::fs::write(
        extra.join("mod.toml"),
        manifest.replace("[mod]", "[mod]\nsides = ['client']"),
    )
    .expect("sides");
    project
        .validate()
        .expect("unused client mod is optional on servers");
    std::fs::write(
        fixture.0.join("game/mods/core/meta.toml"),
        "[game]\nid='stale_game'\nname='Stale name'\ntick_rate=60\n",
    )
    .expect("metadata");
    let options = crate::runtime::LaunchOptions {
        project: Some(project.path.clone()),
        mode: Some(RuntimeMode::Server),
        ..Default::default()
    };
    let writer = std::sync::Arc::new(std::sync::Mutex::new(std::io::BufWriter::new(
        std::fs::File::create(fixture.0.join("game.log")).expect("log"),
    )));
    let loaded = crate::runtime::LoadedGame::load(
        &options,
        &crate::debug::DebugConfig::from_args(&[]),
        &fixture.0,
        writer,
    )
    .expect("load");
    assert_eq!(loaded.meta.game.id, "sample");
    assert_eq!(loaded.meta.game.name, "Sample");
    assert!(loaded.registry.get("client_mod").is_none());
    assert_eq!(
        loaded.registry.startup_scene().expect("startup"),
        Some("core://main")
    );
    project.build.exclude_mods = vec!["client_mod".into()];
    project
        .for_build()
        .expect("independent client mod may be excluded");
    let path = fixture.0.join("game/mods/core/mod.toml");
    let mut manifest: toml::Value =
        toml::from_str(&std::fs::read_to_string(&path).expect("manifest")).expect("parse");
    manifest["initial_scene"] = toml::Value::String("client_mod://main".into());
    manifest["dependencies"]
        .as_table_mut()
        .expect("dependencies")
        .insert("client_mod".into(), toml::Value::String("*".into()));
    std::fs::write(path, toml::to_string(&manifest).expect("serialize")).expect("write");
    assert!(
        project.for_build().is_err(),
        "startup dependency cannot be excluded"
    );
    assert!(
        project.validate().is_err(),
        "a shared mod cannot require a client-only dependency on servers"
    );
}

#[test]
fn macos_xcode_uses_the_macos_build_counter_and_shared_player() -> anyhow::Result<()> {
    let dir = Fixture::new();
    let mut game = create_project(
        &dir.0.join("game"),
        "mac_fixture",
        "Test & Go",
        &crate::development_root().join("engine/resources/core"),
    )?;
    game.build.target = BuildTarget::Macos;
    game.build
        .numbers
        .insert(BuildTarget::Macos.counter_key(), 8);
    game.select_distribution("app-store")?;
    game.platform.macos.bundle_id = "org.example.macgame".into();
    assert_eq!(game.next_number(BuildTarget::Macos)?, 9);
    assert_eq!(game.next_number(BuildTarget::Ios)?, 1);
    let output = dir.0.join("export");
    std::fs::create_dir(&output)?;
    super::macos::write_project(&game, &output)?;
    let plist = std::fs::read_to_string(output.join("Info.plist"))?;
    assert!(plist.contains("Test &amp; Go"));
    assert!(plist.contains("<key>CFBundleVersion</key><string>8</string>"));
    let project = std::fs::read_to_string(output.join("Game.xcodeproj/project.pbxproj"))?;
    assert!(project.contains("org.example.macgame"));
    assert!(project.contains("bin/Whatever"));
    assert!(project.contains(r#"outputPaths = ("$(TARGET_BUILD_DIR)/$(EXECUTABLE_PATH)""#));
    // The installed-game marker routes logs out of the signed app.
    assert!(project.contains("cp build.json "));
    assert!(!project.contains("whatever.wproject"));
    assert!(project.contains(r#"cp bin/native-libraries.json \"$res/\""#));
    assert!(!project.contains(r#"cp bin/native-libraries.json \"$mac/\""#));
    #[cfg(target_os = "macos")]
    {
        let contents = output.join("Game.app/Contents");
        assert_eq!(
            super::installation::player_manifest(&contents.join("MacOS")),
            contents.join("Resources/native-libraries.json")
        );
        assert_eq!(
            super::installation::player_manifest(&output.join("bin")),
            output.join("bin/native-libraries.json")
        );
    }
    assert!(project.contains("ARCHS = arm64"));
    assert!(!project.contains("@SCRIPT@"));
    assert!(output.join("Game.iconset/icon_512x512@2x.png").is_file());
    assert!(!plist.contains("ITSAppUsesNonExemptEncryption"));
    assert!(!output.join("GameCenter.swift").exists());
    assert!(!project.contains("GameKit"));
    assert!(!std::fs::read_to_string(output.join("Game.entitlements"))?.contains("game-center"));
    game.platform.macos.bundle_id.clear();
    game.platform.apple.bundle_id = "org.example.shared".into();
    game.platform.apple.game_center = true;
    for encrypted in [false, true] {
        game.platform.apple.uses_non_exempt_encryption = Some(encrypted);
        let output = dir.0.join(format!("shared-{encrypted}"));
        std::fs::create_dir(&output)?;
        super::macos::write_project(&game, &output)?;
        let plist = std::fs::read_to_string(output.join("Info.plist"))?;
        assert!(plist.contains(&format!(
            "<key>ITSAppUsesNonExemptEncryption</key><{encrypted}/>"
        )));
        let project = std::fs::read_to_string(output.join("Game.xcodeproj/project.pbxproj"))?;
        assert!(project.contains("org.example.shared"));
        assert!(project.contains("-framework GameKit"));
        assert!(project.contains("libWhateverGameCenter.dylib"));
        assert!(
            std::fs::read_to_string(output.join("GameCenter.swift"))?.contains("whatever_gc_start")
        );
        assert!(
            std::fs::read_to_string(output.join("Game.entitlements"))?
                .contains("com.apple.developer.game-center")
        );
    }
    Ok(())
}

#[test]
fn studio_and_default_game_icons_match_the_editor_executable() -> anyhow::Result<()> {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../editor/windows/editor.ico");
    let icon = image::open(path)?.into_rgba8();
    let expected = default_icon_rgba(256);
    assert_eq!(icon.dimensions(), (256, 256));
    assert!(
        icon.as_raw() == &expected,
        "The default game icon differs from Studio's executable icon"
    );
    Ok(())
}
