use super::{Assets, Recipe, cache::DEFAULT_BUDGET};
use crate::{
    mods::{GameInfo, ModRegistry},
    project::Project,
    runtime::{RuntimeMode, StartupProgress},
    vfs::{LayeredVfs, Vfs, VfsPath},
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

#[derive(Default)]
pub struct CookOptions {
    /// An empty, new directory for portable export products.
    pub output: Option<PathBuf>,
    pub workspace: Option<PathBuf>,
    pub explain: bool,
    pub verify: bool,
    pub clean: bool,
    pub preload_only: bool,
}

#[derive(Default, Debug)]
pub struct Report {
    pub hits: usize,
    pub misses: usize,
    pub repaired: usize,
    pub transient: usize,
    pub written: usize,
    pub evicted: usize,
    pub details: Vec<String>,
}

impl std::fmt::Display for Report {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} cache hits, {} cooked, {} invalid, {} transient, {} bytes written, {} evicted",
            self.hits, self.misses, self.repaired, self.transient, self.written, self.evicted
        )
    }
}

#[derive(PartialOrd, Ord, PartialEq, Eq)]
enum Job<'a> {
    Texture(&'a str, Recipe),
    Mesh(&'a str, Option<&'a str>),
    Atlas(usize),
}

impl<'a> Job<'a> {
    fn name(&self, assets: &'a Assets) -> &'a str {
        match self {
            Self::Texture(path, _) | Self::Mesh(path, _) => path,
            Self::Atlas(i) => &assets.atlases[*i].inputs[0],
        }
    }
    fn execute(&self, assets: &Assets, vfs: &dyn Vfs, retain: bool) -> Result<()> {
        // Keep the lock away from I/O, image processing and model import.
        match self {
            Self::Texture(uri, settings) => {
                let pixels = assets.pixels(vfs, uri, *settings)?;
                if retain && let Ok(mut ready) = assets.ready.lock() {
                    ready.image(uri, *settings, pixels);
                }
            }
            Self::Mesh(uri, scene) => {
                let mesh = crate::renderer::render_mesh(vfs, uri, *scene)?;
                assets.usage.validate(assets, uri, *scene, &mesh)?;
                if retain && let Ok(mut ready) = assets.ready.lock() {
                    ready.mesh(uri, *scene, mesh);
                }
            }
            Self::Atlas(i) => {
                let (atlas, _, _) = assets.atlas(vfs, *i)?;
                if retain && let Ok(mut ready) = assets.ready.lock() {
                    ready.atlas(*i, atlas);
                }
            }
        }
        Ok(())
    }
}

impl Assets {
    fn jobs(&self, all: bool) -> Vec<Job<'_>> {
        let mut jobs = BTreeSet::new();
        let wanted = |uri: &String| all || self.preload.contains(uri);
        let mut supplied = BTreeSet::new();
        for (uri, mat) in &self.materials {
            if wanted(uri) {
                if let Some(grid) = &mat.grid {
                    jobs.insert(Job::Texture(uri, mat.settings));
                    supplied.extend(grid.tiles.iter().map(String::as_str));
                }
                for (path, recipe) in mat.images() {
                    jobs.insert(Job::Texture(path, recipe));
                    supplied.insert(path);
                }
            }
        }
        for (uri, recipe) in &self.textures {
            if wanted(uri) {
                if let Some(i) = self.regions.get(uri) {
                    jobs.insert(Job::Atlas(*i));
                } else if !supplied.contains(uri.as_str()) || self.preload.contains(uri) {
                    jobs.insert(Job::Texture(uri, *recipe));
                }
            }
        }
        for uri in self.meshes.keys().filter(|uri| wanted(uri)) {
            if let Some(scenes) = self.scenes.get(uri) {
                for scene in scenes {
                    jobs.insert(Job::Mesh(uri, Some(scene)));
                }
            } else {
                jobs.insert(Job::Mesh(uri, None));
            }
        }
        if all {
            for (path, scene) in self.usage.meshes.keys() {
                jobs.insert(Job::Mesh(path, scene.as_deref()));
            }
        }
        jobs.into_iter().collect()
    }

    pub(crate) fn configure(
        &mut self,
        registry: &ModRegistry,
        game: &GameInfo,
        install: Option<&Path>,
    ) {
        if cfg!(target_arch = "wasm32") || protected(registry) {
            return;
        }
        if let Some(root) = install
            && let Ok(path) = crate::sandbox::resolve_contained(root, "packs/cooked")
            && path.is_dir()
        {
            self.store.shipped = Some(path);
        }
        match game.asset_cache() {
            Ok(path) => self.store.root = Some(path),
            Err(error) => tracing::warn!(%error,"no writable asset cache, using memory"),
        }
    }

    pub(crate) fn startup(
        &self,
        vfs: &dyn Vfs,
        registry: &ModRegistry,
        progress: &StartupProgress,
    ) -> Result<()> {
        self.prepare_scenes(registry, vfs, Some(progress))?;
        // A read-only profile or encrypted package still benefits from the
        // bounded one-shot handoff, even with no persistent store.
        let report = self.prepare(vfs, false, Some(progress))?;
        if report.hits + report.misses + report.transient > 0 {
            tracing::info!("Asset cooker: {report}");
        }
        Ok(())
    }

    /// On the browser main thread, yield to the loading screen between
    /// imports instead of starting the native worker pool.
    #[cfg(target_arch = "wasm32")]
    pub(crate) async fn startup_web(
        &self,
        vfs: &dyn Vfs,
        registry: &ModRegistry,
        loading: impl AsyncFn(&str, &str, usize, usize),
    ) -> Result<()> {
        if !self.preload_scenes.is_empty() {
            loading("Preparing scenes", "", 0, self.preload_scenes.len()).await;
            self.prepare_scenes(registry, vfs, None)?;
        }
        let jobs = self.jobs(false);
        let mut last = web_time::Instant::now();
        for (i, job) in jobs.iter().enumerate() {
            let name = job.name(self);
            if i == 0 || last.elapsed().as_millis() >= 16 {
                loading("Cooking assets", name, i + 1, jobs.len()).await;
                last = web_time::Instant::now();
            }
            job.execute(self, vfs, true)
                .with_context(|| format!("cooking {name}"))?;
        }
        Ok(())
    }

    pub(super) fn prepare(
        &self,
        vfs: &dyn Vfs,
        all: bool,
        progress: Option<&StartupProgress>,
    ) -> Result<Report> {
        let jobs = self.jobs(all);
        let total = jobs.len();
        let completed = AtomicUsize::new(0);
        let run = |job: &Job| -> Result<()> {
            let name = job.name(self);
            if let Some(progress) = progress {
                progress.task(
                    "Cooking assets",
                    name,
                    Some((completed.load(Relaxed) + 1, total)),
                );
            }
            job.execute(self, vfs, progress.is_some())
                .with_context(|| format!("cooking {name}"))?;
            completed.fetch_add(1, Relaxed);
            Ok(())
        };
        // Keep large files, atlas assembly and small mobile targets serial.
        // Parallel work is bounded independently of how many mods are loaded.
        let (small, large): (Vec<_>, Vec<_>) = jobs.iter().partition(|job| {
            !matches!(job, Job::Atlas(_))
                && !self.materials.contains_key(job.name(self))
                && VfsPath::parse(job.name(self))
                    .and_then(|p| vfs.size(&p))
                    .is_some_and(|n| n <= 4 << 20)
        });
        let workers = if cfg!(any(
            target_arch = "wasm32",
            target_os = "android",
            target_os = "ios",
            target_vendor = "uwp"
        )) {
            1
        } else {
            std::thread::available_parallelism()
                .map_or(1, |n| n.get().min(4))
                .min(small.len())
        };
        if workers > 1 {
            let next = AtomicUsize::new(0);
            std::thread::scope(|scope| -> Result<()> {
                let mut threads = Vec::new();
                for _ in 0..workers {
                    threads.push(scope.spawn(|| -> Result<()> {
                        while let Some(job) = small.get(next.fetch_add(1, Relaxed)) {
                            run(job)?;
                        }
                        Ok(())
                    }));
                }
                for worker in threads {
                    worker
                        .join()
                        .map_err(|_| anyhow::anyhow!("asset worker failed"))??;
                }
                Ok(())
            })?;
        } else {
            for job in small {
                run(job)?;
            }
        }
        for job in large {
            run(job)?;
        }
        let store = &self.store;
        let mut details = store
            .events
            .lock()
            .map(|mut items| std::mem::take(&mut *items))
            .unwrap_or_default();
        details.sort();
        Ok(Report {
            hits: store.hits.load(Relaxed),
            misses: store.misses.load(Relaxed),
            repaired: store.repaired.load(Relaxed),
            transient: store.transient.load(Relaxed),
            written: store.written.load(Relaxed),
            details,
            ..Default::default()
        })
    }
}

fn protected(registry: &ModRegistry) -> bool {
    registry
        .packs
        .owners
        .values()
        .any(|files| files.encrypted())
}

impl LayeredVfs {
    pub(crate) fn configure_cooking(
        &mut self,
        registry: &ModRegistry,
        game: &GameInfo,
        root: Option<&Path>,
    ) {
        if let Some(assets) = self.cooking.as_mut() {
            assets.configure(registry, game, root);
            if let Err(error) = assets.store.trim(DEFAULT_BUDGET) {
                tracing::warn!(%error,"could not trim asset cache");
            }
        }
    }
}

/// Offline tools can consume the same raw mip-major texture as Graphics.loadAsset.
pub fn export_material(
    project: &Project,
    uri: &str,
    output: &Path,
    workspace: Option<&Path>,
) -> Result<()> {
    use std::io::Write;
    let (registry, mut vfs) = project.registry_with_mod(RuntimeMode::Client, workspace)?;
    ensure!(
        !protected(&registry),
        "cannot export raw material data from encrypted packs"
    );
    let assets = vfs
        .cooking
        .as_mut()
        .context("missing client cooking plan")?;
    assets.configure(&registry, &project.game, project.path.parent());
    let assets = vfs.cooking().context("asset registry")?;
    let bytes = assets.material_bytes(&vfs, uri, None, 0)?;
    let mut file = fs::File::create_new(output)
        .with_context(|| format!("expected a new file at {}", output.display()))?;
    file.write_all(&bytes)?;
    Ok(())
}

pub fn cook_project(project: &Project, options: &CookOptions) -> Result<Report> {
    ensure!(
        !(options.clean && options.output.is_some()),
        "--clean only applies to the local game cache"
    );
    if !project.modes()?.contains(&RuntimeMode::Client) {
        return Ok(Report::default());
    }
    let (registry, mut vfs) =
        project.registry_with_mod(RuntimeMode::Client, options.workspace.as_deref())?;
    let usage = if options.preload_only {
        vfs.cooking()
            .context("missing client cooking plan")?
            .prepare_scenes(&registry, &vfs, None)?;
        Default::default()
    } else {
        super::usage::Usage::collect(&registry, &vfs)?
    };
    let assets = vfs
        .cooking
        .as_mut()
        .context("missing client cooking plan")?;
    assets.usage = usage;
    let protected = protected(&registry);
    if protected {
        ensure!(
            options.output.is_none() && !options.clean,
            "encrypted projects only support in-memory cooking"
        );
    } else if let Some(path) = &options.output {
        fs::create_dir(path)
            .with_context(|| format!("expected a new output directory: {}", path.display()))?;
        assets.store.root = Some(path.clone());
    } else {
        assets.store.root = Some(project.game.asset_cache()?);
        if project.build.packed
            && let Some(root) = project.path.parent()
        {
            assets.configure(&registry, &project.game, Some(root));
        }
    }
    assets.store.strict = options.verify || options.output.is_some();
    assets.store.explain = options.explain;
    let removed = if options.clean {
        assets.store.trim(0)?
    } else {
        0
    };
    let assets = vfs.cooking().context("asset registry")?;
    let mut report = assets.prepare(&vfs, !options.preload_only, None)?;
    report.evicted = removed;
    if options.output.is_none() {
        report.evicted += assets.store.trim(DEFAULT_BUDGET)?;
    }
    Ok(report)
}
