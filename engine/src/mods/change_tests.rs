use super::delta::Delta;
use crate::packing::ModProject;
use anyhow::Result;
use std::io::Cursor;

#[test]
fn text_relocates_and_refuses_ambiguous_or_overlapping_edits() -> Result<()> {
    let original = b"first\nsecond\nthird\nfourth\nfifth\nlast\n";
    let p = Delta::create(
        "text",
        original,
        b"first\nsecond\nthird\nnew\nfifth\nlast\n",
    )?;
    let shifted = [b"insert\n".as_slice(), original].concat();
    assert_eq!(
        p.apply(&shifted)?,
        b"insert\nfirst\nsecond\nthird\nnew\nfifth\nlast\n"
    );
    assert!(
        p.apply(&[original.as_slice(), original.as_slice()].concat())
            .is_err()
    );
    assert!(
        p.apply(b"first\nsecond\nthird\nother\nfifth\nlast\n")
            .is_err()
    );
    Ok(())
}
#[test]
fn json_merges_disjoint_edits_and_rejects_changes_to_same_value() -> Result<()> {
    let old = br#"{"a/b":1,"list":[1,2],"x":42}"#;
    let one = Delta::create("json", old, br#"{"a/b":2,"list":[1,2],"x":42}"#)?;
    let two = Delta::create("json", old, br#"{"a/b":1,"list":[1,3],"nullable":null}"#)?;
    let two: Delta = serde_json::from_slice(&serde_json::to_vec(&two)?)?;
    let doc = two.apply(&one.apply(old)?)?;
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&doc)?,
        serde_json::json!({"a/b":2,"list":[1,3],"nullable":null})
    );
    assert!(one.apply(&doc).is_err());
    Ok(())
}
#[test]
fn scene_patch_tracks_named_entities_after_insertion() -> Result<()> {
    let patch = Delta::create(
        "json",
        br#"[{"script_id":"player","speed":1}]"#,
        br#"[{"script_id":"player","speed":2}]"#,
    )?;
    let result =
        patch.apply(br#"[{"script_id":"other","speed":1},{"script_id":"player","speed":1}]"#)?;
    let scene: serde_json::Value = serde_json::from_slice(&result)?;
    assert_eq!(scene[0]["speed"], 1);
    assert_eq!(scene[1]["speed"], 2);
    Ok(())
}
#[test]
fn scene_patch_keeps_unrelated_rows_for_insertions_and_deletions() -> Result<()> {
    let a=br#"{"version":1,"entities":[{"name":"old","script_id":"a"},{"name":"keep","script_id":"b"}]}"#;
    let b = br#"{"version":1,"entities":[{"name":"keep","script_id":"b"}]}"#;
    let shifted=br#"{"version":1,"entities":[{"name":"unrelated"},{"name":"old","script_id":"a"},{"name":"keep","script_id":"b"}]}"#;
    let deletion = Delta::create("scene", a, b)?;
    assert!(!serde_json::to_string(&deletion)?.contains("keep"));
    let result = deletion.apply(shifted)?;
    let scene = crate::scene::SceneDocument::parse(&result)?;
    assert_eq!(scene.entities[0].name, "unrelated");
    assert_eq!(scene.entities[1].name, "keep");
    let insertion = Delta::create("scene", b, a)?;
    assert!(!serde_json::to_string(&insertion)?.contains("keep"));
    assert_eq!(
        crate::scene::SceneDocument::parse(&insertion.apply(b)?)?.entities[0].name,
        "old"
    );
    Ok(())
}

#[test]
fn delta_copy_insert_and_full_payload_both_guard_input() -> Result<()> {
    let mut state = 123u32;
    let bytes: Vec<_> = (0..20000)
        .map(|_| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            (state >> 24) as u8
        })
        .collect();
    let mut changed = bytes.clone();
    changed.splice(121..125, [10, 20, 30]);
    let delta = Delta::create("binary", &bytes, &changed)?;
    assert!(matches!(delta, Delta::Binary { .. }));
    assert_eq!(delta.apply(&bytes)?, changed);
    assert!(delta.apply(&changed).is_err());
    let short = Delta::create("binary", &bytes, b"tiny")?;
    assert_eq!(short.apply(&bytes)?, b"tiny");
    assert!(short.apply(b"other").is_err());
    Ok(())
}
#[test]
fn png_edits_compose_by_pixel() -> Result<()> {
    let mut im = image::RgbaImage::from_fn(64, 64, |x, y| {
        image::Rgba([(x * y) as u8, x as u8, y as u8, 255])
    });
    let encode = |im: &image::RgbaImage| -> Result<Vec<u8>> {
        let mut buf = Cursor::new(vec![]);
        im.write_to(&mut buf, image::ImageFormat::Png)?;
        Ok(buf.into_inner())
    };
    let src = encode(&im)?;
    im[(0, 0)][0] = 42;
    let a = Delta::create("binary", &src, &encode(&im)?)?;
    im[(0, 0)][0] = 0;
    im[(30, 30)][1] = 12;
    let b = Delta::create("binary", &src, &encode(&im)?)?;
    let merged = b.apply(&a.apply(&src)?)?;
    let image = image::load_from_memory(&merged)?.into_rgba8();
    assert_eq!(image[(0, 0)][0], 42);
    assert_eq!(image[(30, 30)][1], 12);
    assert!(a.apply(&merged).is_err());
    Ok(())
}
#[test]
fn prism_built_and_loose_resolve_identically() -> Result<()> {
    use crate::runtime::RuntimeMode;
    use crate::vfs::{Vfs, VfsPath};
    let games = crate::development_root().join("games");
    let game = crate::project::Project::open(&games.join("coinwatch"))?;
    let example = games.join("coinwatch_prism");
    let dir = std::env::temp_dir().join(format!("prism-wmod-test-{}", std::process::id()));
    std::fs::create_dir(&dir)?;
    // The sample is an editable workspace. Test its five examples in isolation
    // so opening another asset in Studio cannot change the fixture.
    let root = dir.join("coinwatch_prism");
    for file in [
        "mod.toml",
        "mod.wproject",
        "changes/mixin/core/scripts/ProjectileWeapon.ts",
        "changes/replace/core/libraries/whatever_starter/textures/orange.png",
        "changes/binary/core/textures/coin.png",
        "changes/original/core/textures/coin.png",
        "changes/json/core/prefabs/pulse.wprefab",
        "changes/original/core/prefabs/pulse.wprefab",
        "changes/text/core/prefabs/sentinel.wprefab",
        "changes/original/core/prefabs/sentinel.wprefab",
    ] {
        let dest = root.join(file);
        std::fs::create_dir_all(dest.parent().expect("fixture directory"))?;
        std::fs::copy(example.join(file), dest)?;
    }
    let wmod = dir.join("prism.wmod");
    crate::packing::build_mod(&root, &wmod)?;
    let (base, original) = game.registry(RuntimeMode::Client)?;
    let count = crate::script::bind_target_types(&dir, &base, "core")?;
    assert!(count > 0);
    assert!(
        std::fs::read_to_string(dir.join(".whatever/targets/core/scripts/ProjectileWeapon.d.ts"))?
            .contains("ShotOptions")
    );
    for workspace in [&root, &wmod] {
        let (registry, vfs) = game.registry_with_mod(RuntimeMode::Client, Some(workspace))?;
        assert_eq!(registry.modifications.len(), 5);
        let read = |path: &str| vfs.read(&VfsPath::parse(path).expect("path"));
        let json =
            |path: &str| -> Result<serde_json::Value> { Ok(serde_json::from_slice(&read(path)?)?) };
        assert_eq!(
            json("core://prefabs/sentinel.wprefab")?["entity"]["components"]["core:transform"]["scale"]
                [0],
            1.25
        );
        assert_eq!(
            json("core://prefabs/pulse.wprefab")?["entity"]["components"]["core:mesh_renderer"]["texture"],
            "core://libraries/whatever_starter/textures/pink.png"
        );
        assert_eq!(
            image::load_from_memory(&read("core://textures/coin.png")?)?.into_rgba8(),
            image::load_from_memory(&read(
                "core://libraries/whatever_starter/textures/mint.png"
            )?)?
            .into_rgba8()
        );
        assert_ne!(
            read("core://textures/coin.png")?,
            original.read(&VfsPath::parse("core://textures/coin.png").expect("path"))?
        );
        assert_eq!(
            read("core://libraries/whatever_starter/textures/orange.png")?,
            read("core://libraries/whatever_starter/textures/purple.png")?
        );
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
fn compatibility_requires_specific_identity_or_explicit_universal() -> Result<()> {
    let exact = ModProject::parse(b"version=1\ngame='coinwatch'\ngame_version='=0.1.0'")?;
    assert!(exact.matches("coinwatch", "0.1.0")?);
    assert!(!exact.matches("other", "0.1.0")?);
    assert!(!exact.matches("coinwatch", "0.1.1")?);
    assert!(ModProject::parse(b"version=1\nuniversal=true")?.matches("other", "1.0.0")?);
    assert!(ModProject::parse(b"version=1").is_err());
    Ok(())
}
