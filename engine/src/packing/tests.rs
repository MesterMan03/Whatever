use super::*;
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
"#,
    )?;
    let r = Router::new(&rules)?;
    assert_eq!(r.route("car", "assets/textures/live/a/b.png"), None);
    assert_eq!(r.route("car", "assets/textures/a/b.png"), Some("vehicles"));
    assert_eq!(r.route("car", "scripts/main.ts"), Some("remaining"));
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
fn archive_is_deterministic_seekable_and_detects_corruption() -> Result<()> {
    let dir = test_dir()?;
    let data = vec![42u8; 800_000];
    fs::write(dir.join("a"), &data)?;
    fs::write(dir.join("b"), b"")?;
    let inputs = vec![
        ("car".into(), "data/a".into(), dir.join("a")),
        ("core".into(), "empty".into(), dir.join("b")),
    ];
    let a = dir.join("a.wpak");
    let b = dir.join("b.wpak");
    assert_eq!(archive::write(&a, &inputs)?, archive::write(&b, &inputs)?);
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
    let dir = std::env::temp_dir().join(format!(
        "whatever-wpak-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&dir)?;
    Ok(dir)
}

#[test]
fn worked_format_example_matches_the_writer() -> Result<()> {
    let dir = test_dir()?;
    let file = dir.join("source");
    fs::write(&file, b"abc")?;
    let path = dir.join("misc.wpak");
    let hash = archive::write(&path, &[("core".into(), "hello.txt".into(), file)])?;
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
