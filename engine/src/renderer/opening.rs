//! Desktop and XAML players use the same initial resource batch.
use super::{MeshUpdateTarget, RenderContext, Renderer, Scene, render::OpeningShaders};
use crate::{
    ecs::{CameraComponent, World},
    runtime::StartupProgress,
    vfs::VfsHandle,
};
use std::sync::Arc;

/// Keep presenting the loading view while the first visible batch is
/// decoded and uploaded. The worker owns a private Scene, never a surface
/// or a mutable handle to the live ECS. The first snapshot stays pinned
/// until the completed resources can be installed together.
#[derive(Default)]
pub struct OpeningScene {
    state: Phase,
}

#[derive(Default)]
enum Phase {
    #[default]
    Waiting,
    Loading(std::thread::JoinHandle<(Scene, OpeningShaders)>),
    Ready,
}

impl OpeningScene {
    pub fn loading(&self) -> bool {
        matches!(self.state, Phase::Loading(_))
    }

    /// Return true while this frame should still present the splash.
    pub fn poll(
        &mut self,
        world: &World,
        camera: Option<&CameraComponent>,
        renderer: &mut Renderer,
        vfs: &VfsHandle,
        progress: &StartupProgress,
    ) -> bool {
        match &self.state {
            Phase::Ready => return false,
            Phase::Loading(work) if !work.is_finished() => return true,
            Phase::Loading(_) => {
                if let Phase::Loading(work) = std::mem::replace(&mut self.state, Phase::Ready) {
                    match work.join() {
                        Ok((scene, shaders)) => {
                            renderer.scene = scene;
                            renderer.install_shaders(shaders);
                        }
                        Err(_) => tracing::warn!("Initial scene worker failed, preparing in place"),
                    }
                }
                // The next render pass installs the light volume and live light clusters.
                progress.set("Preparing scene lighting");
                return true;
            }
            Phase::Waiting => {}
        }
        // Limit preloading to the game's opening scene. A later scene
        // change, texture replacement or mod may already own GPU resources.
        if !renderer.scene.entity_meshes.is_empty() || !renderer.scene.entity_sprites.is_empty() {
            self.state = Phase::Ready;
            return false;
        }
        let mut meshes: Vec<_> = world
            .mesh_renderers
            .iter()
            .filter_map(|(&idx, mesh)| {
                let id = world
                    .allocator
                    .live_id(idx)
                    .filter(|id| world.is_active(id))?;
                Some((idx, world.world_transform(&id)?, mesh.clone()))
            })
            .collect();
        if meshes.is_empty() {
            // A sprite-only game must never reopen the splash mid-play.
            if camera.is_some()
                && (!world.screen_panels.is_empty() || !world.sprite_renderers.is_empty())
            {
                self.state = Phase::Ready;
            }
            return false;
        }
        meshes.sort_unstable_by(|a, b| {
            (&a.2.mesh, &a.2.scene, a.0).cmp(&(&b.2.mesh, &b.2.scene, b.0))
        });
        let total = meshes
            .chunk_by(|a, b| a.2.mesh == b.2.mesh && a.2.scene == b.2.scene)
            .count();
        let textures: std::collections::BTreeSet<_> = meshes
            .iter()
            .filter_map(|(_, _, m)| m.texture.clone())
            .collect();
        let progress = progress.clone();
        let vfs = Arc::clone(vfs);
        let device = renderer.ctx.device.clone();
        let queue = renderer.ctx.queue.clone();
        let bgl = renderer.texture_bind_group_layout.clone();
        let compiler = renderer.material_compiler(camera.map_or(1, |c| c.msaa));
        let post = camera.and_then(|c| c.post_shader.clone());
        progress.task("Preparing scene", format!("{} objects", meshes.len()), None);
        let work = std::thread::Builder::new()
            .name("opening-assets".into())
            .spawn(move || {
                let mut scene = Scene::new();
                let mut seen = std::collections::HashSet::new();
                let mut completed = 0;
                let groups = meshes.chunk_by(|a, b| a.2.mesh == b.2.mesh && a.2.scene == b.2.scene);
                for (i, group) in groups.enumerate() {
                    let detail = format!("{completed} of {} objects", meshes.len());
                    progress.task("Loading models", &detail, Some((i + 1, total)));
                    for (idx, transform, mesh_renderer) in group {
                        let texture = mesh_renderer.texture.as_ref().filter(|p| seen.insert(*p));
                        if let Some(path) = texture {
                            progress.task(
                                "Loading surface textures",
                                path.rsplit('/').next().unwrap_or(path),
                                Some((seen.len(), textures.len())),
                            );
                        }
                        let target = MeshUpdateTarget {
                            entity_idx: *idx,
                            transform,
                            mesh_renderer,
                        };
                        let ctx = RenderContext {
                            device: &device,
                            queue: &queue,
                            bgl: &bgl,
                        };
                        if let Err(e) = scene.update_mesh(vfs.as_ref(), target, ctx) {
                            tracing::warn!("Opening mesh {idx}: {e:#}");
                        }
                        completed += 1;
                        if texture.is_some() {
                            progress.task("Loading models", &detail, Some((i + 1, total)));
                        }
                    }
                }
                progress.task(
                    "Submitting scene geometry",
                    format!("{completed} objects"),
                    None,
                );
                queue.submit([]);
                let shaders = compiler.prepare(&scene, vfs.as_ref(), post, &progress);
                scene.pending_reflection_meshes.clear();
                (scene, shaders)
            });
        match work {
            Ok(work) => {
                self.state = Phase::Loading(work);
                true
            }
            Err(error) => {
                tracing::warn!("Starting scene worker: {error}. Preparing in place");
                self.state = Phase::Ready;
                false
            }
        }
    }
}
