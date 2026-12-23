//! An embeddable site and an itch.io upload with index.html at the ZIP root.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};
use whatever_engine::project::{self, Project};
use zip::{ZipWriter, write::SimpleFileOptions};

// Keep the runtime allowlist explicit. Never ship a developer's entire tool directory.
const PLAYER: &[&str] = &[
    "index.html",
    "player.js",
    "guest.js",
    "audio.js",
    "input.js",
    "whatever.js",
    "whatever_bg.wasm",
    "browser.js",
    "LICENSE.txt",
];
const SCRIPTS: &str = "scripts.js";
const GAME: &str = "game.bundle";

fn runtime(
    kit: Option<&Path>,
    progress: &mut impl FnMut(String),
) -> Result<(PathBuf, Option<fs::File>)> {
    if let Some(path) = kit {
        let path = if path.join("web/version.txt").is_file() {
            check_player(&path.join("web"))?
        } else {
            check_player(path)?
        };
        return Ok((path, None));
    }
    if let Some(distribution) = project::distribution_root()? {
        let path = check_player(&distribution.join("web"))
            .context("Reinstall the matching Web player from this editor distribution")?;
        return Ok((path, None));
    }
    let source = whatever_engine::development_root();
    ensure!(
        source.join("tools/build-web.ts").is_file(),
        "Missing Web player build tools. Supply a matching kit with --runtime."
    );
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| source.join("target"));
    let target = std::path::absolute(target)?;
    // The generated SDK and browser modules are shared across Cargo target directories.
    // Hold the checkout lock until the export has copied the runtime kit.
    let shared_target = source.join("target");
    fs::create_dir_all(&shared_target)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(shared_target.join("web-player.lock"))?;
    lock.lock().context("Lock the source Web player kit")?;
    crate::build::run(
        std::process::Command::new("bun")
            .current_dir(&source)
            .env("CARGO_TARGET_DIR", &target)
            .args(["tools/build-web.ts", "--if-needed"]),
        "Checking the source Web player…",
        progress,
    )?;
    // The running editor can be a different version from the checkout.
    Ok((check_player(&target.join("web-player"))?, Some(lock)))
}

fn check_player(root: &Path) -> Result<PathBuf> {
    let version = fs::read_to_string(root.join("version.txt")).with_context(|| {
        format!(
            "Missing web player at {}. Run bun run build:web or specify --runtime <web-player>.",
            root.display()
        )
    })?;
    ensure!(
        version.trim() == env!("CARGO_PKG_VERSION"),
        "Web player version mismatch at {}. Found {}, expected {}.",
        root.display(),
        version.trim(),
        env!("CARGO_PKG_VERSION")
    );
    for file in PLAYER {
        ensure!(root.join(file).is_file(), "web player is missing {file}");
    }
    Ok(root.canonicalize()?)
}

struct Stage(PathBuf);
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn destination(project: &Project, runtime: &Path, path: &Path) -> Result<PathBuf> {
    let path = std::path::absolute(path)?;
    let parent = path
        .parent()
        .context("missing web build parent")?
        .canonicalize()
        .context("web build parent directory must exist")?;
    let path = parent.join(path.file_name().context("missing web build name")?);
    ensure!(
        !project.path.canonicalize()?.starts_with(&path),
        "web export would replace the project"
    );
    for root in project.roots()?.into_iter().chain([runtime.to_owned()]) {
        let root = root.canonicalize()?;
        ensure!(
            !path.starts_with(&root) && !root.starts_with(&path),
            "web build overlaps a mod or the runtime kit"
        );
    }
    if path.try_exists()? {
        ensure!(
            fs::symlink_metadata(&path)?.is_dir(),
            "web export requires an ordinary directory"
        );
        let empty = fs::read_dir(&path)?.next().is_none();
        if !empty {
            let metadata = fs::read(path.join("build.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .unwrap_or_default();
            ensure!(
                metadata["target"] == "web"
                    && metadata["id"] == project.game_id()
                    && path.join("site").join(GAME).is_file()
                    && path.join("site/index.html").is_file(),
                "choose an empty directory or a previous web build of this project"
            );
        }
    }
    Ok(path)
}

pub(super) fn export(
    project: &Project,
    kit: Option<&Path>,
    output: &Path,
    mut progress: impl FnMut(String),
) -> Result<PathBuf> {
    ensure!(
        !project.build.encrypt_packs,
        "disable password protection before exporting to the web"
    );
    let (runtime, runtime_lock) = runtime(kit, &mut progress)?;
    let destination = destination(project, &runtime, output)?;
    let id = project.game_id();
    ensure!(
        whatever_engine::sandbox::valid_storage_id(&id),
        "invalid game ID"
    );
    let stage = destination.with_file_name(format!(
        ".whatever-web-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    ));
    fs::create_dir(&stage)?;
    let stage = Stage(stage);
    let site = stage.0.join("site");
    fs::create_dir(&site)?;
    progress("Compiling client scripts for the browser and packing mounted assets…".into());
    project::write_web_bundle(project, &site.join(GAME), &site.join(SCRIPTS))?;
    for name in PLAYER {
        fs::copy(runtime.join(name), site.join(name))?;
    }
    drop(runtime_lock);
    project::game_icon(project)?.save(site.join("icon.png"))?;
    let entry = site.join("index.html");
    let html = fs::read_to_string(&entry)?;
    fs::write(
        entry,
        html.replacen("</head>", r#"<link rel="icon" href="icon.png"></head>"#, 1),
    )?;
    progress("Creating the itch.io upload ZIP…".into());
    let upload = format!("{id}-web.zip");
    let mut zip = ZipWriter::new(BufWriter::new(fs::File::create_new(stage.0.join(&upload))?));
    let mut size = 0;
    for name in PLAYER.iter().copied().chain([GAME, SCRIPTS, "icon.png"]) {
        let mut file = fs::File::open(site.join(name))?;
        let length = file.metadata()?.len();
        size += length;
        if length > 200_000_000 {
            progress(format!(
                "Warning: {name} is over 200 MB and may exceed the itch.io file limit."
            ));
        }
        let method = if name == GAME {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(method),
        )?;
        std::io::copy(&mut file, &mut zip)?;
    }
    zip.finish()?.flush()?;
    if size > 500_000_000 {
        progress("Warning: this site exceeds 500 MB uncompressed.".into());
    }
    fs::write(
        stage.0.join("build.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "target":"web","id":id,"build_number":project.build_number(),"version":project.game.version,"name":project.game.name,
            "engine":env!("CARGO_PKG_VERSION"),"script_vm":"browser","entry":"site/index.html","upload":upload
        }))?,
    )?;
    project::publish(&stage.0, &destination)?;
    progress(format!(
        "Web build complete: {}",
        project::display_path(&destination.join(&upload))
    ));
    Ok(destination)
}
#[cfg(test)]
mod tests;
