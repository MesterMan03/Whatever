mod create;
mod pak;

use anyhow::{Context, bail, ensure};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
use whatever_engine::project::{self, ModOptions, Project};

const HELP: &str = "Whatever development companion\n\n\
Usage:\n\
  wmod --version                                  Print the shared release version\n\
  wmod cook <project> [--mod <workspace>] [--explain] [--verify] [--clean] [--preload-only] [--output <new-directory>] [--password-stdin]\n\
  wmod cook <project> --material <mod://material.wmat> --output <new-file.bin> [--mod <workspace>]\n\
  wmod create <directory>                         Interactive mod creation\n\
  wmod mod build <directory> --output <filename.wmod>\n\
  wmod mod create <directory> --id <id> [--name <name>] [--project <project>] [--no-scripts]\n\
  wmod project create <directory> --id <id> [--name <name>] [--core <core-mod>]\n\
  wmod project bake-lighting <project-or-directory> <mod_id://scene> [--quality preview|final]\n\
  wmod project check <project-or-directory>\n\
  wmod project bind-sdk <project-or-directory>\n\
  wmod project add <project-or-directory> <mod-directory>\n\
  wmod package <project-or-directory> --output <build-directory> [--target desktop|windows|linux|macos|android|ios|xbox|web] [--sub-platform standalone|steam|microsoft-store|app-store] [--script-vm wasm|jsc-trusted] [--runtime <kit>] [--pre-cook] [--encrypt] [--password-stdin]\n\
  wmod pak --help                                 Plan, build, inspect, verify and unpack WPAK files\n\
  wmod library pack <folder> --output <file.wasset>\n\
  wmod library inspect <file.wasset>\n\
  wmod library import <file.wasset> --project <project> --mod <id>\n\
  wmod runtime-kit --player <binary> --launcher <binary> --source <checkout> --output <new-directory>\n";

struct Arguments {
    positional: Vec<String>,
    options: BTreeMap<String, String>,
}
impl Arguments {
    fn parse(args: &[String], allowed: &[&str]) -> anyhow::Result<Self> {
        let mut result = Self {
            positional: Vec::new(),
            options: BTreeMap::new(),
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            if let Some(key) = arg.strip_prefix("--") {
                ensure!(allowed.contains(&key), "unknown option --{key}");
                let value = if matches!(
                    key,
                    "no-scripts"
                        | "encrypt"
                        | "password-stdin"
                        | "script-cache"
                        | "explain"
                        | "verify"
                        | "clean"
                        | "preload-only"
                        | "pre-cook"
                ) {
                    String::new()
                } else {
                    let value = args
                        .next()
                        .with_context(|| format!("--{key} needs a value"))?;
                    ensure!(
                        !value.starts_with("--") && !value.is_empty(),
                        "--{key} needs a value"
                    );
                    value.clone()
                };
                ensure!(
                    result.options.insert(key.into(), value).is_none(),
                    "duplicate option --{key}"
                );
            } else {
                result.positional.push(arg.clone());
            }
        }
        Ok(result)
    }
    fn at(&self, index: usize, label: &str) -> anyhow::Result<&str> {
        self.positional
            .get(index)
            .map(String::as_str)
            .with_context(|| format!("missing {label}"))
    }
    fn required(&self, key: &str) -> anyhow::Result<&str> {
        self.options
            .get(key)
            .map(String::as_str)
            .with_context(|| format!("missing --{key}"))
    }
    fn count(&self, count: usize) -> anyhow::Result<()> {
        ensure!(
            self.positional.len() == count,
            "expected {count} positional arguments; run wmod --help"
        );
        Ok(())
    }
}

use whatever_engine::packing::{PackPassword, PasswordRequired};

fn build_password(project: &mut Project, args: &Arguments) -> anyhow::Result<()> {
    project.build.encrypt_packs |= args.options.contains_key("encrypt");
    if project.build.encrypt_packs {
        project.build.password = Some(PackPassword::for_build(
            args.options.contains_key("password-stdin"),
        )?);
    } else {
        ensure!(
            !args.options.contains_key("password-stdin"),
            "use --encrypt to protect this build"
        );
    }
    Ok(())
}
fn with_unlock<T>(
    args: &Arguments,
    mut operation: impl FnMut(Option<&PackPassword>) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    match operation(None) {
        Err(err) if err.is::<PasswordRequired>() => {
            let password = if args.options.contains_key("password-stdin") {
                PackPassword::from_stdin()?
            } else {
                PackPassword::prompt(false)?
            };
            operation(Some(&password))
        }
        result => result,
    }
}
fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .without_time()
        .with_target(false)
        .with_writer(std::io::stderr)
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() == 1 && matches!(args[0].as_str(), "--version" | "-V") {
        use std::io::Write;
        std::io::stdout().write_all(format!("wmod {}\n", env!("CARGO_PKG_VERSION")).as_bytes())?;
        return Ok(());
    }
    if args.first().is_some_and(|s| s == "pak") {
        return pak::run(&args[1..]);
    }
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        use std::io::Write;
        std::io::stdout().write_all(HELP.as_bytes())?;
        return Ok(());
    }
    if args[0] == "create" {
        ensure!(
            args.len() <= 2,
            "use wmod mod create for noninteractive options"
        );
        return create::run(args.get(1).map(String::as_str).unwrap_or("."));
    }
    let action = args[0].as_str();
    let (subcommand, tail) = if matches!(action, "project" | "mod" | "library") {
        (
            args.get(1)
                .context("missing subcommand; run wmod --help")?
                .as_str(),
            &args[2..],
        )
    } else {
        ("", &args[1..])
    };
    match (action, subcommand) {
        ("cook", "") => {
            use std::io::Write;
            use whatever_engine::cooking::{CookOptions, cook_project};
            if tail.is_empty()
                || matches!(tail, [flag] if matches!(flag.as_str(),"--help"|"-h"|"help"))
            {
                std::io::stdout().write_all(
                    b"wmod cook <project> [options]
wmod cook <project> --material <mod://material.wmat> --output <new-file.bin> [--mod <workspace>]

Resolve replacements and patches, then prepare client assets. By default the
full cook also checks scene and prefab references. Sources stay editable.

  --mod <workspace>         Preview changes from this mod
  --verify                  Read back and validate newly written objects
  --explain                 List each product, cache result and short content key
  --preload-only            Prepare only rules marked preload = true
  --clean                   Evict local cook products before rebuilding
  --output <new-directory>  Write a portable cache instead of the game cache
  --material <uri>          Export a grid or array as raw RGBA8 in mip order
  --password-stdin          Read an encrypted project's password from stdin

Use wmod package --pre-cook to ship the cache with the source assets.
Encrypted projects can be checked in memory only.
",
                )?;
                return Ok(());
            }
            let args = Arguments::parse(
                tail,
                &[
                    "material",
                    "mod",
                    "output",
                    "explain",
                    "verify",
                    "clean",
                    "preload-only",
                    "password-stdin",
                ],
            )?;
            args.count(1)?;
            let mut project = Project::open(Path::new(args.at(0, "project")?))?;
            let options = CookOptions {
                output: args.options.get("output").map(PathBuf::from),
                workspace: args.options.get("mod").map(PathBuf::from),
                clean: args.options.contains_key("clean"),
                explain: args.options.contains_key("explain"),
                verify: args.options.contains_key("verify"),
                preload_only: args.options.contains_key("preload-only"),
            };
            if let Some(uri) = args.options.get("material") {
                ensure!(
                    !options.clean && !options.explain && !options.verify && !options.preload_only,
                    "--material accepts only --output, --mod and --password-stdin"
                );
                return with_unlock(&args, |password| {
                    project.build.password = password.cloned();
                    whatever_engine::cooking::export_material(
                        &project,
                        uri,
                        Path::new(args.required("output")?),
                        options.workspace.as_deref(),
                    )
                });
            }
            let report = with_unlock(&args, |password| {
                project.build.password = password.cloned();
                cook_project(&project, &options)
            })?;
            let mut out = std::io::stdout().lock();
            for detail in &report.details {
                writeln!(out, "{detail}")?;
            }
            writeln!(out, "{report}")?;
        }
        ("mod", "build") => {
            let args = Arguments::parse(tail, &["output"])?;
            args.count(1)?;
            whatever_engine::packing::build_mod(
                Path::new(args.at(0, "mod directory")?),
                Path::new(args.required("output")?),
            )?;
        }
        ("library", "pack") => {
            let args = Arguments::parse(tail, &["output"])?;
            args.count(1)?;
            let library =
                project::AssetLibrary::from_directory(Path::new(args.at(0, "library folder")?))?;
            library.write(Path::new(args.required("output")?))?;
            tracing::info!(name=%library.manifest.name, files=library.files.len(), "packed asset library");
        }
        ("library", "inspect") => {
            let args = Arguments::parse(tail, &[])?;
            args.count(1)?;
            let library = project::AssetLibrary::open(Path::new(args.at(0, "library archive")?))?;
            use std::io::Write;
            std::io::stdout().write_all(format!("{:#?}\n", library.manifest).as_bytes())?;
            tracing::info!(
                files = library.files.len(),
                "archive validated without executing content"
            );
        }
        ("library", "import") => {
            let args = Arguments::parse(tail, &["project", "mod"])?;
            args.count(1)?;
            let library = project::AssetLibrary::open(Path::new(args.at(0, "library archive")?))?;
            let project = Project::open(Path::new(args.required("project")?))?;
            let imported = project.import_library(args.required("mod")?, &library)?;
            tracing::info!(path=%imported.directory.display(), reused=imported.reused, "imported editable library");
        }
        ("project", "create") => {
            let args = Arguments::parse(tail, &["id", "name", "core"])?;
            args.count(1)?;
            let id = args.required("id")?;
            let name = args.options.get("name").map(String::as_str).unwrap_or(id);
            let core = args
                .options
                .get("core")
                .map(PathBuf::from)
                .map(Ok)
                .unwrap_or_else(project::default_core)?;
            let project =
                project::create_project(Path::new(args.at(0, "directory")?), id, name, &core)?;
            tracing::info!(path=%whatever_engine::project::display_path(&project.path), "created project");
        }
        ("project", "bind-sdk") => {
            let args = Arguments::parse(tail, &[])?;
            args.count(1)?;
            let path = Path::new(args.at(0, "project")?);
            let root = if path.is_file() {
                path.parent().context("project directory")?
            } else {
                path
            };
            if root.join("mod.wproject").is_file() {
                let target = root.join(".whatever/game.path");
                if target.is_file() {
                    Project::open(Path::new(std::fs::read_to_string(target)?.trim()))?
                        .bind_mod_sdks(root)?;
                } else {
                    project::bind_sdk(root)?;
                }
            } else {
                Project::open(path)?.bind_sdks()?;
            }
            tracing::info!("SDK binding updated");
        }
        ("project", "bake-lighting") => {
            use whatever_engine::{
                lighting::{BakeControl, BakeQuality},
                runtime::RuntimeMode,
                scene::{SceneDocument, scene_path},
                vfs::Vfs,
            };
            let args = Arguments::parse(tail, &["quality"])?;
            args.count(2)?;
            let project = Project::open(Path::new(args.at(0, "project")?))?;
            let scene = scene_path(args.at(1, "scene")?)?;
            let quality = match args.options.get("quality").map(String::as_str) {
                Some("preview") => BakeQuality::Preview,
                None | Some("final") => BakeQuality::Final,
                _ => bail!("--quality must be preview or final"),
            };
            let (_, vfs) = project.registry(RuntimeMode::Client)?;
            let doc = SceneDocument::parse(&vfs.read(&scene)?)?;
            let control = BakeControl::default();
            let report = project.bake_lighting(&scene.mod_id, &doc, quality, &control)?;
            tracing::info!(
                "{} probes, {} triangles, {} baked and {} mixed sources → {}",
                report.volume.grid.count(),
                report.triangles,
                report.baked,
                report.mixed,
                report.asset
            );
        }
        ("project", "check") => {
            let args = Arguments::parse(tail, &["password-stdin"])?;
            args.count(1)?;
            let mut project = Project::open(Path::new(args.at(0, "project")?))?;
            with_unlock(&args, |password| {
                project.build.password = password.cloned();
                project.validate()
            })?;
            tracing::info!("project, dependencies, scripts and scenes are valid");
        }
        ("project", "add") => {
            let args = Arguments::parse(tail, &[])?;
            args.count(2)?;
            Project::open(Path::new(args.at(0, "project")?))?
                .add_mod(Path::new(args.at(1, "mod directory")?))?;
            tracing::info!("added mod to project");
        }
        ("mod", "create") => {
            let args = Arguments::parse(tail, &["id", "name", "project", "no-scripts"])?;
            args.count(1)?;
            let id = args.required("id")?;
            let mut options = ModOptions::new(
                id,
                args.options.get("name").map(String::as_str).unwrap_or(id),
            );
            options.scripts = !args.options.contains_key("no-scripts");
            let mut project = args
                .options
                .get("project")
                .map(|path| Project::open(Path::new(path)))
                .transpose()?;
            if let Some(project) = &project {
                project.validate()?;
                ensure!(
                    !project
                        .manifests()?
                        .iter()
                        .any(|(_, mod_)| mod_.meta.id == id),
                    "mod ID already exists in project"
                );
            }
            let root = project::create_mod(Path::new(args.at(0, "directory")?), &options)?;
            if let Some(project) = &mut project {
                project.add_mod(&root)?;
            }
            tracing::info!(path=%whatever_engine::project::display_path(&root), "created mod");
        }
        ("package", "") => {
            let args = Arguments::parse(
                tail,
                &[
                    "runtime",
                    "output",
                    "target",
                    "pre-cook",
                    "sub-platform",
                    "script-vm",
                    "encrypt",
                    "password-stdin",
                ],
            )?;
            args.count(1)?;
            let mut collection = Project::open(Path::new(args.at(0, "project")?))?;
            collection.build.pre_cook |= args.options.contains_key("pre-cook");
            if let Some(target) = args.options.get("target") {
                collection.build.target = target.parse()?;
            }
            if let Some(distribution) = args.options.get("sub-platform") {
                collection.select_distribution(distribution)?;
            }
            if let Some(vm) = args.options.get("script-vm") {
                collection.build.script_vm = vm.parse()?;
                anyhow::ensure!(
                    collection.build.target.supports_jsc()
                        || collection.build.script_vm == project::ScriptVm::Wasm,
                    "{} builds only support --script-vm wasm",
                    collection.build.target.os()
                );
            }
            if !collection.build.target.supports_password()
                || collection.distribution() == project::Distribution::AppStore
            {
                anyhow::ensure!(
                    !collection.build.encrypt_packs
                        && !args.options.contains_key("encrypt")
                        && !args.options.contains_key("password-stdin"),
                    "password protection is unavailable for {} builds",
                    if collection.distribution() == project::Distribution::AppStore {
                        "Mac App Store"
                    } else {
                        collection.build.target.os()
                    }
                );
            }
            build_password(&mut collection, &args)?;
            let destination = Path::new(args.required("output")?);
            let output = whatever_project_build::build_game(
                &collection,
                args.options.get("runtime").map(Path::new),
                destination,
                |line| tracing::info!("{line}"),
            )?;
            tracing::info!(path=%whatever_engine::project::display_path(&output), "packaged game");
        }
        ("runtime-kit", "") => {
            let args = Arguments::parse(tail, &["player", "launcher", "source", "output"])?;
            args.count(0)?;
            project::create_runtime_kit(
                Path::new(args.required("player")?),
                Path::new(args.required("launcher")?),
                Path::new(args.required("source")?),
                Path::new(args.required("output")?),
            )?;
            tracing::info!("created runtime kit");
        }
        _ => bail!("unknown command; run wmod --help"),
    }
    Ok(())
}
