//! Portable patch payloads. Offsets and lengths in a downloaded patch are untrusted.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[cfg(not(target_os = "ios"))]
use sha2::{Digest, Sha256};
use std::io::{Cursor, Write};
#[cfg(target_os = "ios")]
use whatever_script_vm::apple_hash::Sha256;
pub(super) const LIMIT: usize = 64 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(super) enum Delta {
    Replace(String),
    Exact {
        hash: String,
        bytes: String,
    },
    Binary {
        hash: String,
        ops: Vec<Op>,
    },
    Pixels {
        width: u32,
        height: u32,
        runs: Vec<Run>,
    },
    Text(Vec<Hunk>),
    Json(Vec<Edit>),
    Scene(Vec<Edit>),
}
#[derive(Serialize, Deserialize)]
pub(super) enum Op {
    Copy(usize, usize),
    Insert(String),
}
#[derive(Serialize, Deserialize)]
pub(super) struct Run {
    offset: usize,
    old: String,
    new: String,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Hunk {
    line: usize,
    before: String,
    old: String,
    new: String,
    after: String,
}
#[derive(Serialize, Deserialize)]
pub(super) struct Edit {
    path: String,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    old: Option<Value>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present"
    )]
    new: Option<Value>,
}
// A missing field is a deletion. A present null remains JSON null.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}
fn pointer(doc: &Value, path: &str) -> Result<String> {
    ensure!(path.is_empty() || path.starts_with('/'), "bad JSON pointer");
    let mut resolved = String::new();
    let mut node = Some(doc);
    for part in path.split('/').skip(1) {
        let key = part.replace("~1", "/").replace("~0", "~");
        let segment = if let (Some(Value::Array(rows)), Some(id)) = (node, key.strip_prefix('@')) {
            let mut found = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.get("script_id").and_then(Value::as_str) == Some(id));
            let (index, _) = found.next().context("missing entity for JSON patch")?;
            ensure!(found.next().is_none(), "ambiguous entity for JSON patch");
            index.to_string()
        } else {
            part.into()
        };
        resolved.push('/');
        resolved.push_str(&segment);
        node = node.and_then(|v| v.pointer(&format!("/{segment}")));
    }
    Ok(resolved)
}
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn size(bytes: &[u8]) -> Result<usize> {
    let mut total = 0;
    for chunk in bytes.chunks(256 * 1024) {
        let mut out = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        out.write_all(chunk)?;
        total += out.finish()?.len().min(chunk.len());
    }
    Ok(total)
}
fn diff_json(a: &Value, b: &Value, path: String, edits: &mut Vec<Edit>) {
    if a == b {
        return;
    }
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            for k in a.keys().chain(b.keys().filter(|k| !a.contains_key(*k))) {
                let p = format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"));
                if let (Some(x), Some(y)) = (a.get(k), b.get(k)) {
                    diff_json(x, y, p, edits)
                } else {
                    edits.push(Edit {
                        path: p,
                        old: a.get(k).cloned(),
                        new: b.get(k).cloned(),
                    })
                }
            }
        }
        // Keep hierarchy additions and removals local to the changed rows.
        // Named removals resolve against the current scene, even after reordering.
        (Value::Array(a), Value::Array(b))
            if a.len() != b.len() && (path == "/entities" || path.ends_with("/children")) =>
        {
            let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
            let suffix = a[prefix..]
                .iter()
                .rev()
                .zip(b[prefix..].iter().rev())
                .take_while(|(x, y)| x == y)
                .count();
            let old = &a[prefix..a.len() - suffix];
            let new = &b[prefix..b.len() - suffix];
            let common = old.len().min(new.len());
            for i in 0..common {
                diff_json(&old[i], &new[i], format!("{path}/{}", prefix + i), edits);
            }
            for i in (common..old.len()).rev() {
                let key = old[i]
                    .get("script_id")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| format!("@{}", s.replace('~', "~0").replace('/', "~1")))
                    .unwrap_or_else(|| (prefix + i).to_string());
                edits.push(Edit {
                    path: format!("{path}/{key}"),
                    old: Some(old[i].clone()),
                    new: None,
                });
            }
            for (i, item) in new.iter().enumerate().skip(common) {
                let key = if suffix == 0 {
                    "-".to_owned()
                } else {
                    format!("+{}", prefix + i)
                };
                edits.push(Edit {
                    path: format!("{path}/{key}"),
                    old: None,
                    new: Some(item.clone()),
                });
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (x, y)) in a.iter().zip(b).enumerate() {
                let key = match x.get("script_id").and_then(Value::as_str) {
                    Some(id) if !id.is_empty() && x.get("script_id") == y.get("script_id") => {
                        format!("@{}", id.replace('~', "~0").replace('/', "~1"))
                    }
                    _ => i.to_string(),
                };
                diff_json(x, y, format!("{path}/{key}"), edits)
            }
        }
        _ => edits.push(Edit {
            path,
            old: Some(a.clone()),
            new: Some(b.clone()),
        }),
    }
}
fn text_diff(a: &str, b: &str) -> Vec<Hunk> {
    let a: Vec<_> = a.split_inclusive('\n').collect();
    let b: Vec<_> = b.split_inclusive('\n').collect();
    changed_lines(&a, &b)
        .into_iter()
        .map(|(old, new)| Hunk {
            line: old.start,
            before: a[old.start.saturating_sub(3)..old.start].concat(),
            after: a[old.end..(old.end + 3).min(a.len())].concat(),
            old: a[old].concat(),
            new: b[new].concat(),
        })
        .collect()
}

/// Zero-based original and working ranges for the editor and contextual patch builder.
pub fn changed_lines(
    a: &[&str],
    b: &[&str],
) -> Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> {
    let (mut i, mut j) = (0, 0);
    let mut edits = Vec::new();
    while i < a.len() || j < b.len() {
        if a.get(i) == b.get(j) {
            i += 1;
            j += 1;
            continue;
        }
        let (start, out) = (i, j);
        // Bounded lookahead keeps long, unrelated files linear.
        let mut next = None;
        for d in 1..=64 {
            for x in 0..=d {
                if i + x < a.len() && j + d - x < b.len() && a[i + x] == b[j + d - x] {
                    next = Some((i + x, j + d - x));
                    break;
                }
            }
            if next.is_some() {
                break;
            }
        }
        (i, j) = next.unwrap_or((a.len(), b.len()));
        edits.push((start..i, out..j));
    }
    edits
}
fn apply_text(src: &str, edits: &[Hunk]) -> Result<Vec<u8>> {
    let mut offsets = vec![0];
    for line in src.split_inclusive('\n') {
        offsets.push(offsets.last().copied().unwrap_or_default() + line.len())
    }
    let mut result = Vec::new();
    let mut cursor = 0;
    ensure!(
        edits.len().saturating_mul(src.len()) <= 512 * 1024 * 1024,
        "text patch too complex"
    );
    for h in edits {
        let mut best = None;
        let mut tie = false;
        for &at in &offsets {
            if at < cursor || !src[at..].starts_with(&h.old) {
                continue;
            }
            let left = src[..at].ends_with(&h.before) && (!h.before.is_empty() || at == 0);
            let end = at + h.old.len();
            let right =
                src[end..].starts_with(&h.after) && (!h.after.is_empty() || end == src.len());
            let score = left as u8 + right as u8;
            if score == 0 || (h.old.is_empty() && score != 2) {
                continue;
            }
            match best {
                Some((s, _)) if s > score => (),
                Some((s, _)) if s == score => tie = true,
                _ => {
                    best = Some((score, at));
                    tie = false
                }
            }
        }
        ensure!(!tie, "ambiguous text near line {}", h.line + 1);
        let (_, at) = best.with_context(|| format!("text conflict near line {}", h.line + 1))?;
        result.extend_from_slice(&src.as_bytes()[cursor..at]);
        result.extend_from_slice(h.new.as_bytes());
        cursor = at + h.old.len();
    }
    result.extend_from_slice(&src.as_bytes()[cursor..]);
    Ok(result)
}
pub fn preview_png(data: &[u8]) -> Result<egui::ColorImage> {
    ensure!(data.starts_with(b"\x89PNG"), "not a PNG");
    let im = png(data)?;
    Ok(egui::ColorImage::from_rgba_unmultiplied(
        [im.width() as usize, im.height() as usize],
        im.as_raw(),
    ))
}
/// Encode straight RGBA pixels without changing their RGB or alpha channels.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    use image::ImageEncoder;
    ensure!(
        width > 0
            && height > 0
            && rgba.len() <= LIMIT
            && u64::from(width) * u64::from(height) == (rgba.len() as u64) / 4
            && rgba.len().is_multiple_of(4),
        "Invalid texture size"
    );
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        rgba,
        width,
        height,
        image::ExtendedColorType::Rgba8,
    )?;
    Ok(png)
}
fn png(data: &[u8]) -> Result<image::RgbaImage> {
    let mut reader = image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(LIMIT as u64);
    reader.limits(limits);
    let im = reader.decode()?;
    ensure!(
        u64::from(im.width()) * u64::from(im.height()) <= LIMIT as u64 / 4,
        "image too large"
    );
    Ok(im.into_rgba8())
}
/// Change a sampled color (or all visible colors) while preserving the original
/// alpha channel, including RGB under transparent pixels.
pub fn recolor_png(data: &[u8], from: Option<[u8; 3]>, to: [u8; 3]) -> Result<Vec<u8>> {
    let mut image = png(data)?;
    let mut count = 0usize;
    for pixel in image.pixels_mut() {
        if pixel[3] != 0 && from.is_none_or(|rgb| pixel.0[..3] == rgb) {
            pixel.0[..3].copy_from_slice(&to);
            count += 1;
        }
    }
    ensure!(count > 0, "No matching visible pixels in this texture");
    encode_png(image.width(), image.height(), image.as_raw())
}

#[test]
fn recoloring_preserves_alpha_and_unselected_pixels() -> Result<()> {
    let bytes = encode_png(3, 1, &[9, 8, 7, 128, 9, 8, 7, 0, 9, 8, 6, 255])?;
    let colored = recolor_png(&bytes, Some([9, 8, 7]), [1, 2, 3])?;
    assert_eq!(
        png(&colored)?.as_raw(),
        &[1, 2, 3, 128, 9, 8, 7, 0, 9, 8, 6, 255]
    );
    ensure!(encode_png(1, 1, &[]).is_err(), "rejected empty image");
    Ok(())
}
fn binary(a: &[u8], b: &[u8]) -> Delta {
    const BLOCK: usize = 64;
    let mut index = std::collections::HashMap::new();
    for (i, chunk) in a.as_chunks::<BLOCK>().0.iter().enumerate() {
        index.entry(chunk.as_slice()).or_insert(i * BLOCK);
    }
    let (mut i, mut start) = (0, 0);
    let mut ops = Vec::new();
    while i + BLOCK <= b.len() {
        if let Some(&offset) = index.get(&b[i..i + BLOCK]) {
            if i > start {
                ops.push(Op::Insert(STANDARD.encode(&b[start..i])))
            }
            let mut n = BLOCK;
            while i + n < b.len() && a.get(offset + n) == Some(&b[i + n]) {
                n += 1
            }
            ops.push(Op::Copy(offset, n));
            i += n;
            start = i
        } else {
            i += 1
        }
    }
    if start < b.len() {
        ops.push(Op::Insert(STANDARD.encode(&b[start..])))
    }
    Delta::Binary { hash: hash(a), ops }
}
impl Delta {
    pub(super) fn create(mode: &str, a: &[u8], b: &[u8]) -> Result<Self> {
        ensure!(
            a.len() <= LIMIT && b.len() <= LIMIT,
            "patch input exceeds 64 MiB"
        );
        Ok(match mode {
            "replace" => Self::Replace(STANDARD.encode(b)),
            "scene" => {
                let mut edits = Vec::new();
                diff_json(
                    &serde_json::to_value(crate::scene::SceneDocument::parse(a)?)?,
                    &serde_json::to_value(crate::scene::SceneDocument::parse(b)?)?,
                    String::new(),
                    &mut edits,
                );
                Self::Scene(edits)
            }
            "json" => {
                let mut edits = vec![];
                diff_json(
                    &serde_json::from_slice(a)?,
                    &serde_json::from_slice(b)?,
                    String::new(),
                    &mut edits,
                );
                Self::Json(edits)
            }
            "text" => Self::Text(text_diff(std::str::from_utf8(a)?, std::str::from_utf8(b)?)),
            "binary" => {
                let mut d = binary(a, b);
                let exact = Self::Exact {
                    hash: hash(a),
                    bytes: STANDARD.encode(b),
                };
                if size(&serde_json::to_vec(&exact)?)? <= size(&serde_json::to_vec(&d)?)? {
                    d = exact
                }
                if a.starts_with(b"\x89PNG") && b.starts_with(b"\x89PNG") {
                    let (old, new) = (png(a)?, png(b)?);
                    if old.dimensions() == new.dimensions() {
                        let mut runs = Vec::new();
                        let mut i = 0;
                        while i < old.len() {
                            if old.as_raw()[i..i + 4] == new.as_raw()[i..i + 4] {
                                i += 4;
                                continue;
                            }
                            let start = i;
                            while i < old.len() && old.as_raw()[i..i + 4] != new.as_raw()[i..i + 4]
                            {
                                i += 4
                            }
                            runs.push(Run {
                                offset: start,
                                old: STANDARD.encode(&old.as_raw()[start..i]),
                                new: STANDARD.encode(&new.as_raw()[start..i]),
                            });
                            if runs.len() > 65536 {
                                break;
                            }
                        }
                        if runs.len() <= 65536 {
                            let p = Self::Pixels {
                                width: old.width(),
                                height: old.height(),
                                runs,
                            };
                            if size(&serde_json::to_vec(&p)?)? < size(&serde_json::to_vec(&d)?)? {
                                d = p
                            }
                        }
                    }
                }
                d
            }
            _ => anyhow::bail!("unknown modification type {mode}"),
        })
    }
    pub(super) fn apply(&self, input: &[u8]) -> Result<Vec<u8>> {
        ensure!(input.len() <= LIMIT, "patch target too large");
        let bytes = match self {
            Self::Replace(data) => STANDARD.decode(data)?,
            Self::Exact {
                hash: expected,
                bytes,
            } => {
                ensure!(*expected == hash(input), "binary baseline changed");
                STANDARD.decode(bytes)?
            }
            Self::Binary {
                hash: expected,
                ops,
            } => {
                ensure!(*expected == hash(input), "binary baseline changed");
                let mut out = Vec::new();
                for op in ops {
                    match op {
                        Op::Copy(at, n) => {
                            let part = input
                                .get(*at..at.saturating_add(*n))
                                .context("invalid copy range")?;
                            ensure!(
                                part.len() <= LIMIT - out.len(),
                                "patch exceeds output limit"
                            );
                            out.extend_from_slice(part)
                        }
                        Op::Insert(data) => out.extend(STANDARD.decode(data)?),
                    }
                    ensure!(out.len() <= LIMIT, "patch exceeds output limit");
                }
                out
            }
            Self::Pixels {
                width,
                height,
                runs,
            } => {
                let mut im = png(input)?;
                ensure!(
                    im.dimensions() == (*width, *height),
                    "texture dimensions changed"
                );
                for run in runs {
                    let old = STANDARD.decode(&run.old)?;
                    let new = STANDARD.decode(&run.new)?;
                    let target = im
                        .as_mut()
                        .get_mut(run.offset..run.offset.saturating_add(old.len()))
                        .context("invalid pixel range")?;
                    ensure!(
                        target == old && new.len() == old.len(),
                        "overlapping pixel edits at {}",
                        run.offset / 4
                    );
                    target.copy_from_slice(&new);
                }
                let mut out = Cursor::new(Vec::new());
                im.write_to(&mut out, image::ImageFormat::Png)?;
                out.into_inner()
            }
            Self::Text(edits) => apply_text(std::str::from_utf8(input)?, edits)?,
            Self::Json(edits) | Self::Scene(edits) if edits.is_empty() => input.to_vec(),
            Self::Json(edits) | Self::Scene(edits) => {
                let mut doc: Value = if matches!(self, Self::Scene(_)) {
                    serde_json::to_value(crate::scene::SceneDocument::parse(input)?)?
                } else {
                    serde_json::from_slice(input)?
                };
                for e in edits {
                    let path = pointer(&doc, &e.path)?;
                    ensure!(
                        doc.pointer(&path) == e.old.as_ref(),
                        "JSON conflict at {}",
                        e.path
                    );
                    if let (Some(value), Some(dst)) = (&e.new, doc.pointer_mut(&path)) {
                        *dst = value.clone()
                    } else {
                        let (parent, k) = path.rsplit_once('/').context("invalid JSON change")?;
                        let container =
                            doc.pointer_mut(parent).context("missing JSON container")?;
                        if let Some(list) = container.as_array_mut() {
                            if let Some(value) = &e.new {
                                let index = if k == "-" {
                                    list.len()
                                } else {
                                    k.strip_prefix('+').context("invalid insertion")?.parse()?
                                };
                                ensure!(index <= list.len(), "invalid insertion index");
                                list.insert(index, value.clone());
                            } else {
                                let index: usize = k.parse()?;
                                ensure!(index < list.len(), "invalid removal index");
                                list.remove(index);
                            }
                            continue;
                        }
                        let map = container.as_object_mut().context("missing JSON object")?;
                        let k = k.replace("~1", "/").replace("~0", "~");
                        if let Some(v) = &e.new {
                            map.insert(k, v.clone());
                        } else {
                            map.remove(&k);
                        }
                    }
                }
                serde_json::to_vec_pretty(&doc)?
            }
        };
        ensure!(bytes.len() <= LIMIT, "patch exceeds output limit");
        Ok(bytes)
    }
}
