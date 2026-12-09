use crate::tooling::ExecutableBrand;
use ::windows::Win32::System::LibraryLoader::{
    BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
};
use ::windows::core::PCWSTR;
use anyhow::ensure;
use image::{DynamicImage, ImageFormat};
use std::io::Cursor;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

// Win32 resource names may encode a numeric ID instead of an address.
fn resource_id(id: u16) -> PCWSTR {
    PCWSTR(std::ptr::without_provenance(usize::from(id)))
}
fn wide(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn align(bytes: &mut Vec<u8>) {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
}
fn node(key: &str, kind: u16, value_len: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut result = vec![0, 0];
    result.extend(value_len.to_le_bytes());
    result.extend(kind.to_le_bytes());
    result.extend(wide(key));
    align(&mut result);
    result.extend(value);
    for child in children {
        align(&mut result);
        result.extend(child);
    }
    let len = result.len() as u16;
    result[..2].copy_from_slice(&len.to_le_bytes());
    result
}
fn version(project: &ExecutableBrand) -> anyhow::Result<Vec<u8>> {
    let version = semver::Version::parse(project.version)?;
    ensure!(
        [version.major, version.minor, version.patch]
            .iter()
            .all(|n| *n <= 65535),
        "game version fields must fit in 16 bits"
    );
    let ms = ((version.major as u32) << 16) | version.minor as u32;
    let ls = (version.patch as u32) << 16;
    let fixed: [u32; 13] = [
        0xfeef04bd, 0x10000, ms, ls, ms, ls, 0x3f, 0, 0x40004, 1, 0, 0, 0,
    ];
    let strings = [
        ("FileDescription", project.name),
        ("ProductName", project.name),
        ("CompanyName", project.company),
        ("FileVersion", project.version),
        ("ProductVersion", project.version),
    ]
    .iter()
    .map(|(key, value)| {
        let value = wide(value);
        node(key, 1, (value.len() / 2) as u16, &value, &[])
    })
    .collect::<Vec<_>>();
    let table = node("040904B0", 1, 0, &[], &strings);
    let strings = node("StringFileInfo", 1, 0, &[], &[table]);
    let translation = node("Translation", 0, 4, &[9, 4, 0xb0, 4], &[]);
    let vars = node("VarFileInfo", 1, 0, &[], &[translation]);
    Ok(node(
        "VS_VERSION_INFO",
        0,
        52,
        &fixed
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>(),
        &[strings, vars],
    ))
}
pub fn apply(
    project: &ExecutableBrand,
    executable: &Path,
    image: &DynamicImage,
) -> anyhow::Result<()> {
    let path: Vec<u16> = executable.as_os_str().encode_wide().chain([0]).collect();
    let update = unsafe { BeginUpdateResourceW(PCWSTR(path.as_ptr()), false)? };
    let result = (|| -> anyhow::Result<()> {
        let sizes = [16_u32, 24, 32, 48, 64, 128, 256];
        let mut group = vec![0, 0, 1, 0, sizes.len() as u8, 0];
        for (index, size) in sizes.iter().enumerate() {
            let mut png = Cursor::new(Vec::new());
            image
                .resize_exact(*size, *size, image::imageops::FilterType::Lanczos3)
                .write_to(&mut png, ImageFormat::Png)?;
            let png = png.into_inner();
            let id = (index + 1) as u16;
            unsafe {
                UpdateResourceW(
                    update,
                    resource_id(3),
                    resource_id(id),
                    0,
                    Some(png.as_ptr().cast()),
                    png.len() as u32,
                )?;
            }
            group.extend([*size as u8, *size as u8, 0, 0]);
            group.extend(1_u16.to_le_bytes());
            group.extend(32_u16.to_le_bytes());
            group.extend((png.len() as u32).to_le_bytes());
            group.extend(id.to_le_bytes());
        }
        let version = version(project)?;
        unsafe {
            UpdateResourceW(
                update,
                resource_id(14),
                resource_id(1),
                0,
                Some(group.as_ptr().cast()),
                group.len() as u32,
            )?;
            UpdateResourceW(
                update,
                resource_id(16),
                resource_id(1),
                0x409,
                Some(version.as_ptr().cast()),
                version.len() as u32,
            )?;
        }
        Ok(())
    })();
    unsafe {
        EndUpdateResourceW(update, result.is_err())?;
    }
    result
}
