#[path = "../windows-fxc-cache.rs"]
mod cache;
#[test]
fn roundtrip_and_failures() -> Result<(), Box<dyn std::error::Error>> {
    let k = cache::key("test", "vert", "vs_5_1", 123).ok_or("no BCrypt")?;
    for other in [
        cache::key("test_", "vert", "vs_5_1", 123),
        cache::key("test", "vert2", "vs_5_1", 123),
        cache::key("test", "vert", "ps_5_1", 123),
        cache::key("test", "vert", "vs_5_1", 124),
    ] {
        assert_ne!(other, Some(k));
    }
    let root = std::env::var("LOCALAPPDATA")?;
    let mut blob = vec![0u8; 56];
    blob[..4].copy_from_slice(b"DXBC");
    blob[24] = 56;
    cache::store(&k, &blob).ok_or("failed to store")?;
    assert_eq!(cache::lookup(&k), Some(blob.clone()));
    let file = std::fs::read_dir(std::path::Path::new(&root).join("Whatever/fxc-v1"))?
        .next()
        .ok_or("missing cache file")??
        .path();
    let mut data = std::fs::read(&file)?;
    data[44] ^= 1;
    std::fs::write(&file, &data)?;
    assert_eq!(cache::lookup(&k), None);
    std::fs::write(&file, b"broken")?;
    assert_eq!(cache::lookup(&k), None);
    cache::store(&k, &blob).ok_or("failed to replace")?;
    assert_eq!(cache::lookup(&k), Some(blob));
    Ok(())
}
