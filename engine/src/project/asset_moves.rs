//! Typed material and model edits participate in the project move transaction.
//! Preserve TOML comments, ordering, numeric parameters and unrelated strings.
use super::files::replace_prefix;
use crate::vfs::VfsPath;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

type Field = toml::Spanned<String>;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Inputs {
    shader: Option<Field>,
    texture: Option<Field>,
    auxiliary: Option<Field>,
    slots: BTreeMap<String, Field>,
    layers: Vec<Layer>,
    grid: Option<Grid>,
}

#[derive(Deserialize)]
struct Layer {
    texture: Field,
}
#[derive(Deserialize)]
struct Grid {
    tiles: Vec<Field>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Rules {
    preload_scenes: Vec<Field>,
    textures: Vec<Rule>,
    meshes: Vec<Rule>,
}
#[derive(Deserialize)]
struct Rule {
    include: Vec<Field>,
}

pub(super) fn rewrite(
    bytes: &[u8],
    uri: &str,
    rules: bool,
    old: &str,
    new: &str,
) -> Result<Option<Vec<u8>>> {
    if uri.to_ascii_lowercase().ends_with(".gltf") {
        return model(bytes, uri, old, new);
    }
    let text = std::str::from_utf8(bytes)?;
    let (mut fields, old, new) = if rules {
        let path = VfsPath::parse(uri).context("invalid cooking rule path")?;
        let root = format!("{}://", path.mod_id);
        let (Some(a), Some(b)) = (old.strip_prefix(&root), new.strip_prefix(&root)) else {
            return Ok(None);
        };
        let rules: Rules = toml::from_str(text)?;
        let mut fields = rules
            .textures
            .into_iter()
            .chain(rules.meshes)
            .flat_map(|rule| rule.include)
            .collect::<Vec<_>>();
        fields.extend(rules.preload_scenes);
        (fields, a, b)
    } else {
        let material: Inputs = toml::from_str(text)?;
        let mut fields = Vec::new();
        fields.extend(material.shader);
        fields.extend(material.texture);
        fields.extend(material.auxiliary);
        fields.extend(material.slots.into_values());
        fields.extend(material.layers.into_iter().map(|l| l.texture));
        if let Some(grid) = material.grid {
            fields.extend(grid.tiles);
        }
        (fields, old, new)
    };
    fields.sort_unstable_by_key(|s| std::cmp::Reverse(s.span().start));
    let mut output = None;
    for field in fields {
        let path = field.get_ref();
        let value = replace_prefix(path, old, new);
        if value != *path {
            let span = field.span();
            let literal = if text[span.clone()].starts_with('\'') && !value.contains('\'') {
                format!("'{value}'")
            } else {
                toml::Value::String(value).to_string()
            };
            output
                .get_or_insert_with(|| text.to_owned())
                .replace_range(span, &literal);
        }
    }
    Ok(output.map(String::into_bytes))
}

fn model(bytes: &[u8], uri: &str, old: &str, new: &str) -> Result<Option<Vec<u8>>> {
    let base = VfsPath::parse(uri).context("model path")?;
    let owner = format!("{}://", base.mod_id);
    if !old.starts_with(&owner) {
        return Ok(None);
    }
    let dest = VfsPath::parse(&replace_prefix(uri, old, new)).context("new model path")?;
    let mut doc: serde_json::Value = serde_json::from_slice(bytes)?;
    let mut changed = false;
    for field in ["buffers", "images"] {
        let Some(items) = doc.get_mut(field).and_then(|v| v.as_array_mut()) else {
            continue;
        };
        for item in items {
            let Some(current) = item["uri"].as_str().filter(|v| !v.starts_with("data:")) else {
                continue;
            };
            // Leave unsupported inputs (e.g. optional vendor image formats) untouched.
            let Ok(source) = crate::renderer::model_dependency(&base, current, field == "images")
            else {
                continue;
            };
            let target = replace_prefix(&source.as_string(), old, new);
            if crate::renderer::model_dependency(&dest, current, field == "images")
                .is_ok_and(|v| v.as_string() == target)
            {
                continue;
            }
            let target = VfsPath::parse(&target).context("new dependency path")?;
            let relative = path_from(&dest.path, &target.path);
            crate::renderer::model_dependency(&dest, &relative, field == "images")?;
            item["uri"] = relative.into();
            changed = true;
        }
    }
    if changed {
        Ok(Some(serde_json::to_vec_pretty(&doc)?))
    } else {
        Ok(None)
    }
}

fn path_from(base: &str, to: &str) -> String {
    use std::fmt::Write as _;
    let mut parts: Vec<_> = base.split('/').collect();
    parts.pop();
    let target: Vec<_> = to.split('/').collect();
    let shared = parts
        .iter()
        .zip(&target)
        .take_while(|(a, b)| a == b)
        .count();
    let mut out = "../".repeat(parts.len() - shared);
    for byte in target[shared..].join("/").bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}
