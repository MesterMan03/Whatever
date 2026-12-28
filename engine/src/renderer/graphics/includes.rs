//! Small, deterministic include system for mod graphics pipelines.
//! Each source belongs to the same VFS owner as the validated root. No
//! filesystem or global search paths, and no global cache across mods.
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, Result, ensure};
use std::collections::HashSet;

const PREFIX: &str = "// whatever:include";
const MAX_BYTES: usize = 256 * 1024;
const MAX_FILES: usize = 64;
const MAX_DEPTH: usize = 16;

#[derive(Default)]
pub(in crate::renderer) struct Source {
    pub text: String,
    files: Vec<String>,
    /// One location per expanded line. Only retained until validation.
    lines: Vec<(usize, usize)>,
}

struct Loader<'a> {
    vfs: &'a dyn Vfs,
    owner: &'a str,
    bytes: usize,
    stack: Vec<String>,
    seen: HashSet<String>,
    source: Source,
}

impl Source {
    pub fn read(vfs: &dyn Vfs, root: &VfsPath) -> Result<Self> {
        let mut loader = Loader {
            vfs,
            owner: &root.mod_id,
            bytes: 0,
            stack: Vec::new(),
            seen: HashSet::new(),
            source: Self::default(),
        };
        loader.include(&root.path)?;
        Ok(loader.source)
    }

    pub fn diagnostic(&self, at: Option<(u32, u32)>, message: String) -> anyhow::Error {
        if let Some((line, col)) = at
            && let Some(&(file, original)) = self.lines.get(line.saturating_sub(1) as usize)
        {
            return anyhow::anyhow!("{}:{original}:{col}\n{message}", self.files[file]);
        }
        anyhow::anyhow!("{}\n{message}", self.files[0])
    }
}

impl Loader<'_> {
    fn include(&mut self, path: &str) -> Result<()> {
        ensure!(
            !self.stack.iter().any(|name| name == path),
            "cyclic shader include {} -> {path}",
            self.stack.join(" -> ")
        );
        if !self.seen.insert(path.to_owned()) {
            return Ok(());
        }
        ensure!(
            self.stack.len() < MAX_DEPTH,
            "shader include depth exceeds {MAX_DEPTH}"
        );
        ensure!(
            self.seen.len() <= MAX_FILES,
            "shader includes exceed {MAX_FILES} files"
        );
        let asset = VfsPath {
            mod_id: self.owner.to_owned(),
            path: path.to_owned(),
        };
        let bytes = self
            .vfs
            .read(&asset)
            .with_context(|| format!("reading {}", asset.as_string()))?;
        self.bytes = self.bytes.saturating_add(bytes.len());
        ensure!(
            self.bytes <= MAX_BYTES,
            "graphics shader exceeds 256 KiB including all sources"
        );
        let text = std::str::from_utf8(&bytes)
            .with_context(|| format!("invalid UTF-8 in {}", asset.as_string()))?;
        let file = self.source.files.len();
        self.source.files.push(asset.as_string());
        self.stack.push(path.to_owned());
        let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
        for (index, line) in text.lines().enumerate() {
            let n = index + 1;
            if let Some(parameter) = line.trim().strip_prefix(PREFIX) {
                let name = parameter
                    .trim()
                    .strip_prefix('"')
                    .and_then(|v| v.strip_suffix('"'))
                    .with_context(|| format!("{path}:{n} expected {PREFIX} \"file.wgsl\""))?;
                ensure!(
                    name.ends_with(".wgsl")
                        && name
                            .split('/')
                            .all(|segment| !matches!(segment, "" | "." | "..")
                                && segment.bytes().all(|c| c.is_ascii_alphanumeric()
                                    || matches!(c, b'.' | b'-' | b'_'))),
                    "{path}:{n} expected a relative WGSL path inside this directory"
                );
                let child = format!("{dir}{name}");
                self.include(&child)
                    .with_context(|| format!("{path}:{n} includes {child}"))?;
            } else {
                self.source.lines.push((file, n));
                self.source.text.push_str(line);
                self.source.text.push('\n');
            }
        }
        self.stack.pop();
        Ok(())
    }
}
