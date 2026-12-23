use super::*;
fn input(
    owner: &str,
    name: &str,
    source: std::path::PathBuf,
    compress: bool,
) -> archive::InputFile {
    archive::InputFile {
        owner: owner.into(),
        name: name.into(),
        source,
        compress,
    }
}
use anyhow::Result;
use std::{
    fs,
    io::{Seek, SeekFrom, Write},
};
#[test]
fn routes_extensions_and_applies_first_matching_mod_rule() -> Result<()> {
    use super::routing::{Router, default_pack};
    for (name, expected) in [
        ("entry.MTS", "scripts"),
        ("sound.ogg", "audio"),
        ("m.glb", "models"),
        ("cover.JPEG", "textures"),
        ("level.wscene", "scenes"),
        ("actor.wprefab", "prefabs"),
        ("lit.wgsl", "shaders"),
        ("caption.ttf", "fonts"),
        ("data.json", "misc"),
        ("LICENSE", "misc"),
    ] {
        assert_eq!(default_pack(name), expected);
    }
    let rules: Packing = toml::from_str(
        r#"mode="custom"
default_pack="remaining"
[[rules]]
include=["assets/textures/live/**"]
pack=false
[[rules]]
include=["assets/textures/**"]
pack="vehicles"
compress=false
[[rules]]
include=["assets/**"]
pack="other"
"#,
    )?;
    let r = Router::new(&rules)?;
    assert_eq!(r.route("car", "assets/textures/live/a/b.png"), None);
    assert_eq!(
        r.route("car", "assets/textures/a/b.png"),
        Some(routing::Target {
            name: "vehicles",
            compress: false
        })
    );
    assert_eq!(
        r.route("car", "assets/other.bin"),
        Some(routing::Target {
            name: "other",
            compress: true
        })
    );
    assert_eq!(
        r.route("car", "scripts/main.ts"),
        Some(routing::Target {
            name: "remaining",
            compress: true
        })
    );
    assert!(
        Router::new(&toml::from_str(
            "[[rules]]\ninclude=['**']\npack=false\ncompress=false"
        )?)
        .is_err()
    );
    assert_eq!(r.route("car", "mod.toml"), None);
    assert_eq!(r.route("core", "meta.toml"), None);
    assert_eq!(
        Router::new(&toml::from_str("mode='none'")?)?.route("core", "audio.wav"),
        None
    );
    assert!(Router::new(&toml::from_str("default_pack='../oops'")?).is_err());
    Ok(())
}
#[test]
fn stored_and_compressed_entries_can_share_an_archive() -> Result<()> {
    let dir = test_dir()?;
    let data = vec![42u8; 800_000];
    let source = dir.join("sample");
    fs::write(&source, &data)?;
    let inputs = [
        input("car", "baked.bin", source.clone(), false),
        input("car", "source.txt", source, true),
    ];
    let password = PackPassword::new("an example password".into())?;
    for (name, key) in [("plain.wpak", None), ("protected.wpak", Some(&password))] {
        let path = dir.join(name);
        archive::write(&path, &inputs, key)?;
        let a = Archive::unlock(&path, key)?;
        assert_eq!(a.entries[0].deflated_chunks(), 0);
        assert_eq!(a.entries[1].deflated_chunks(), 4);
        for i in 0..2 {
            let mut out = vec![];
            a.copy_entry(i, &mut out)?;
            assert_eq!(out.len(), data.len());
            assert!(out == data);
        }
        a.verify()?;
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}
#[test]
fn archive_is_deterministic_seekable_and_detects_corruption() -> Result<()> {
    let dir = test_dir()?;
    let data = vec![42u8; 800_000];
    fs::write(dir.join("a"), &data)?;
    fs::write(dir.join("b"), b"")?;
    let inputs = vec![
        input("car", "data/a", dir.join("a"), true),
        input("core", "empty", dir.join("b"), true),
    ];
    let a = dir.join("a.wpak");
    let b = dir.join("b.wpak");
    assert_eq!(
        archive::write(&a, &inputs, None)?,
        archive::write(&b, &inputs, None)?
    );
    assert_eq!(fs::read(&a)?, fs::read(&b)?);
    {
        let archive = Archive::open(&a)?;
        let mut out = vec![];
        archive.copy_entry(0, &mut out)?;
        assert_eq!(out, data);
        archive.verify()?;
    }
    {
        let mut f = fs::OpenOptions::new().write(true).open(&a)?;
        f.seek(SeekFrom::Start(64))?;
        f.write_all(&[0xff; 8])?;
    }
    assert!(Archive::open(&a)?.verify().is_err());
    {
        let mut f = fs::OpenOptions::new().write(true).open(&b)?;
        f.seek(SeekFrom::Start(8))?;
        f.write_all(&u64::MAX.to_le_bytes())?;
    }
    assert!(Archive::open(&b).is_err());
    fs::remove_dir_all(dir)?;
    Ok(())
}

fn test_dir() -> Result<std::path::PathBuf> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "whatever-wpak-test-{}-{}-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    Ok(dir)
}

#[test]
fn packed_stage_prunes_only_empty_mod_branches() -> Result<()> {
    let dir = test_dir()?;
    let root = dir.join("mods");
    let core = root.join("core");
    let guest = root.join("guest");
    fs::create_dir_all(core.join("assets/props/room"))?;
    fs::create_dir_all(core.join("scripts"))?;
    fs::create_dir_all(guest.join("assets/textures"))?;
    fs::create_dir_all(guest.join("assets/user"))?;
    fs::create_dir(dir.join("branding"))?;
    fs::write(core.join("mod.toml"), b"keep")?;
    fs::write(guest.join("assets/user/config.json"), b"{}")?;
    super::catalog::prune_empty_children(&root)?;
    assert!(!core.join("assets").exists());
    assert!(!core.join("scripts").exists());
    assert!(!guest.join("assets/textures").exists());
    assert_eq!(fs::read(core.join("mod.toml"))?, b"keep");
    assert_eq!(fs::read(guest.join("assets/user/config.json"))?, b"{}");
    assert!(dir.join("branding").is_dir());
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn worked_format_example_matches_the_writer() -> Result<()> {
    let dir = test_dir()?;
    let file = dir.join("source");
    fs::write(&file, b"abc")?;
    let path = dir.join("misc.wpak");
    let hash = archive::write(&path, &[input("core", "hello.txt", file, true)], None)?;
    assert_eq!(
        hash,
        "1016916c661889a011b74972248ad35c511e9a790cfc79db7d5ff033ab8c429d"
    );
    let bytes = fs::read(&path)?;
    assert_eq!(bytes.len(), 250);
    assert_eq!(&bytes[8..16], &67u64.to_le_bytes());
    assert_eq!(&bytes[16..24], &183u64.to_le_bytes());
    assert_eq!(&bytes[64..67], b"abc");
    let guide = include_str!("../../../docs/PACKING.md");
    assert!(guide.contains(std::str::from_utf8(&bytes[67..])?));
    assert!(guide.contains(&hash));
    Archive::open(&path)?.verify()?;
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn encrypted_archives_hide_and_authenticate_index_and_payload() -> Result<()> {
    let dir = test_dir()?;
    let source = dir.join("source");
    let data = b"secret test marker".repeat(30000);
    fs::write(&source, &data)?;
    let inputs = [input("core", "private-name.txt", source, true)];
    let a = dir.join("a.wpak");
    let b = dir.join("b.wpak");
    let password = PackPassword::new("an example password".into())?;
    let other = PackPassword::new("different".into())?;
    assert_ne!(
        archive::write(&a, &inputs, Some(&password))?,
        archive::write(&b, &inputs, Some(&password))?
    );
    let bytes = fs::read(&a)?;
    assert!(!bytes.windows(16).any(|s| s == b"private-name.txt"));
    assert!(
        Archive::open(&a)
            .err()
            .is_some_and(|e| e.is::<PasswordRequired>())
    );
    assert!(
        Archive::unlock(&a, Some(&other))
            .err()
            .is_some_and(|e| e.is::<UnlockFailed>())
    );
    let mut out = vec![];
    Archive::unlock(&a, Some(&password))?.copy_entry(0, &mut out)?;
    assert_eq!(out, data);
    let mut altered = bytes.clone();
    altered[64] ^= 1;
    fs::write(&a, altered)?;
    assert!(Archive::unlock(&a, Some(&password))?.verify().is_err());
    let mut altered = bytes;
    *altered.last_mut().expect("nonempty fixture") ^= 1;
    fs::write(&a, altered)?;
    assert!(Archive::unlock(&a, Some(&password)).is_err());
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[test]
fn decrypts_independent_v2_fixture() -> Result<()> {
    use base64::Engine;
    let guide = include_str!("../../../docs/PACKING.md");
    let encoded = guide
        .split("```base64")
        .nth(1)
        .and_then(|s| s.split("```").next())
        .expect("documented fixture")
        .trim();
    let dir = test_dir()?;
    let path = dir.join("misc.wpak");
    fs::write(
        &path,
        base64::engine::general_purpose::STANDARD.decode(encoded)?,
    )?;
    let archive = Archive::unlock(&path, Some(&PackPassword::new("format test only".into())?))?;
    assert_eq!(archive.entries[0].path, "hello.txt");
    let mut plain = Vec::new();
    archive.copy_entry(0, &mut plain)?;
    assert_eq!(plain, b"abc");
    drop(archive);
    fs::remove_dir_all(dir)?;
    Ok(())
}
