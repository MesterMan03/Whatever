use super::{
    FrameLights, GpuDirectionalLight, GpuLightingData, MeshUpdateTarget, RenderContext, Renderer,
    SpriteUpdateTarget,
};
use crate::ecs::World;
use crate::script::RenderCommand;
use crate::vfs::Vfs;

pub fn apply_render_command(
    cmd: &RenderCommand,
    renderer: &mut Renderer,
    world: &World,
    vfs: &dyn Vfs,
) {
    let index = cmd.key().1;
    let pose = if matches!(
        cmd,
        RenderCommand::RemoveMesh { .. }
            | RenderCommand::RemoveText { .. }
            | RenderCommand::RemoveSprite { .. }
    ) {
        None
    } else {
        world
            .allocator
            .live_id(index)
            .filter(|id| world.is_active(id))
            .and_then(|id| world.world_transform(&id))
    };
    apply_at_pose(cmd, renderer, world, vfs, pose.as_ref());
}

fn apply_at_pose(
    cmd: &RenderCommand,
    renderer: &mut Renderer,
    world: &World,
    vfs: &dyn Vfs,
    pose: Option<&crate::ecs::Transform>,
) {
    match (cmd, pose) {
        (RenderCommand::UpsertSprite { entity_idx }, Some(world_transform)) => {
            let Some(sprite) = world.sprite_renderers.get(entity_idx) else {
                return;
            };
            let target = SpriteUpdateTarget {
                entity_idx: *entity_idx,
                transform: world_transform,
                sprite,
            };
            let ctx = RenderContext {
                device: &renderer.ctx.device,
                queue: &renderer.ctx.queue,
                bgl: &renderer.texture_bind_group_layout,
            };
            if let Err(e) = renderer.scene.update_sprite(vfs, target, ctx) {
                tracing::warn!("update_sprite error (entity {}): {e}", entity_idx);
            }
        }
        (
            RenderCommand::RemoveSprite { entity_idx } | RenderCommand::UpsertSprite { entity_idx },
            _,
        ) => {
            renderer.scene.remove_sprite(*entity_idx);
        }
        (RenderCommand::UpsertText { entity_idx }, Some(world_transform)) => {
            let Some(text_comp) = world.text_renderers.get(entity_idx) else {
                return;
            };
            let ctx = RenderContext {
                device: &renderer.ctx.device,
                queue: &renderer.ctx.queue,
                bgl: &renderer.texture_bind_group_layout,
            };
            if let Err(e) =
                renderer
                    .text
                    .upsert_text(ctx, vfs, *entity_idx, world_transform, text_comp)
            {
                tracing::warn!("upsert_text error (entity {}): {e}", entity_idx);
            }
        }
        (
            RenderCommand::RemoveText { entity_idx } | RenderCommand::UpsertText { entity_idx },
            _,
        ) => {
            renderer.text.remove_text(*entity_idx);
        }
        (RenderCommand::UpsertMesh { entity_idx }, Some(world_transform)) => {
            let Some(mesh_comp) = world.mesh_renderers.get(entity_idx) else {
                return;
            };
            let target = MeshUpdateTarget {
                entity_idx: *entity_idx,
                transform: world_transform,
                mesh_renderer: mesh_comp,
            };
            let ctx = RenderContext {
                device: &renderer.ctx.device,
                queue: &renderer.ctx.queue,
                bgl: &renderer.texture_bind_group_layout,
            };
            if let Err(e) = renderer.scene.update_mesh(vfs, target, ctx) {
                tracing::warn!("update_mesh error (entity {}): {e}", entity_idx);
            }
        }
        (
            RenderCommand::RemoveMesh { entity_idx } | RenderCommand::UpsertMesh { entity_idx },
            _,
        ) => {
            renderer.scene.remove_mesh(*entity_idx);
        }
    }
}

pub fn collect_lights(world: &World) -> FrameLights {
    use bytemuck::Zeroable;

    let mut data = GpuLightingData::zeroed();

    // Additive ambient: sum all ambient light components.
    for (_, al) in world.ambient_lights.iter().filter(|(i, _)| {
        world
            .allocator
            .live_id(**i)
            .is_some_and(|id| world.is_active(&id))
    }) {
        let c = glam::Vec3::from(al.color) * al.intensity;
        data.ambient_color = (glam::Vec3::from(data.ambient_color) + c).to_array();
        data.ambient_intensity = 1.0;
    }

    // Directional lights (up to 4).
    let mut dir_count = 0u32;
    let mut sun_bounds = [[0.; 4]; 4];
    for (&index, dl) in world
        .directional_lights
        .iter()
        .filter(|(i, _)| {
            world
                .allocator
                .live_id(**i)
                .is_some_and(|id| world.is_active(&id))
        })
        .take(4)
    {
        if dl.shadows
            && dl.intensity > 0.
            && dl.shadow_radius > 0.
            && let Some(id) = world.allocator.live_id(index)
        {
            let [x, y, z] = world.world_transform(&id).unwrap_or_default().position;
            sun_bounds[dir_count as usize] = [x, y, z, dl.shadow_radius];
        }
        data.dir_lights[dir_count as usize] = GpuDirectionalLight {
            direction: dl.direction,
            _pad0: 0.0,
            color: dl.color,
            intensity: dl.intensity,
        };
        dir_count += 1;
    }
    data.dir_light_count = dir_count;

    let mut lights = FrameLights {
        global: data,
        sun_bounds,
        ..Default::default()
    };
    lights.collect_local(world);
    lights
}

/// Render commands already include children of an edited parent. Revisit
/// those rows through the last interpolated sample, including their first
/// settled frame. Static scenery does not need another hierarchy traversal.
#[derive(Default)]
pub struct RenderPoses {
    poses: PoseMap,
    dirty: std::collections::HashMap<u32, Option<web_time::Instant>>,
    initialized: bool,
}
type PoseMap = std::collections::HashMap<u32, (crate::ecs::EntityId, crate::ecs::Transform)>;
impl RenderPoses {
    /// Upserts for active entities will run against interpolated poses
    /// during sync. Avoid uploading an authoritative pose just to overwrite it.
    pub fn apply_updates(
        &mut self,
        commands: impl IntoIterator<Item = RenderCommand>,
        history: Option<&crate::presentation::MotionHistory>,
        renderer: &mut Renderer,
        world: &World,
        vfs: &dyn Vfs,
    ) {
        for command in commands {
            let index = command.key().1;
            self.poses.remove(&index);
            self.dirty
                .insert(index, history.and_then(|h| h.settled_at()));
            if matches!(
                command,
                RenderCommand::UpsertMesh { .. }
                    | RenderCommand::UpsertSprite { .. }
                    | RenderCommand::UpsertText { .. }
            ) && world
                .allocator
                .live_id(index)
                .is_some_and(|id| world.is_active(&id))
            {
                continue;
            }
            apply_render_command(&command, renderer, world, vfs);
        }
    }

    pub fn invalidate(&mut self, index: u32, history: &crate::presentation::MotionHistory) {
        self.poses.remove(&index);
        self.dirty.insert(index, history.settled_at());
    }
    pub fn sync(
        &mut self,
        renderer: &mut Renderer,
        world: &World,
        vfs: &dyn Vfs,
        now: web_time::Instant,
    ) {
        self.sync_profiled(renderer, world, vfs, now, &mut Default::default());
    }
    pub fn sync_profiled(
        &mut self,
        renderer: &mut Renderer,
        world: &World,
        vfs: &dyn Vfs,
        now: web_time::Instant,
        track: &mut crate::profiler::Track,
    ) {
        if !self.initialized {
            // The loading worker may have prepared just the meshes. Also
            // cover initial worlds supplied without an explicit change list.
            self.initialized = true;
            for index in render_indices(world) {
                self.dirty.entry(index).or_insert(None);
            }
        }
        let poses = &mut self.poses;
        self.dirty.retain(|&index, until| {
            sync_pose(index, renderer, world, vfs, poses);
            until.is_some_and(|end| now < end)
        });
        track.mark("Entity poses");
        // Joint rows may move even if their owning mesh did not.
        renderer.scene.sync_skins(world);
        track.mark("Joint palettes");
        renderer.sync_panels(world, vfs);
        track.mark("Screen panels");
    }
}
fn render_indices(world: &World) -> impl Iterator<Item = u32> + '_ {
    world
        .mesh_renderers
        .keys()
        .chain(world.sprite_renderers.keys())
        .chain(world.text_renderers.keys())
        .copied()
}

/// Full scan for clients without the simulation's render command stream.
pub fn sync_render_transforms(
    renderer: &mut Renderer,
    world: &World,
    vfs: &dyn Vfs,
    cache: &mut PoseMap,
) {
    cache.retain(|index, (id, _)| {
        world.is_alive(id)
            && (world.mesh_renderers.contains_key(index)
                || world.sprite_renderers.contains_key(index)
                || world.text_renderers.contains_key(index))
    });
    for index in render_indices(world) {
        sync_pose(index, renderer, world, vfs, cache);
    }
    renderer.scene.sync_skins(world);
    renderer.sync_panels(world, vfs);
}

fn sync_pose(
    index: u32,
    renderer: &mut Renderer,
    world: &World,
    vfs: &dyn Vfs,
    cache: &mut PoseMap,
) {
    let Some(id) = world
        .allocator
        .live_id(index)
        .filter(|id| world.is_active(id))
    else {
        return;
    };
    let Some(pose) = world.world_transform(&id) else {
        return;
    };
    if cache
        .get(&index)
        .is_some_and(|(last_id, last)| *last_id == id && *last == pose)
    {
        return;
    }
    for command in [
        world
            .mesh_renderers
            .contains_key(&index)
            .then_some(RenderCommand::UpsertMesh { entity_idx: index }),
        world
            .sprite_renderers
            .contains_key(&index)
            .then_some(RenderCommand::UpsertSprite { entity_idx: index }),
        world
            .text_renderers
            .contains_key(&index)
            .then_some(RenderCommand::UpsertText { entity_idx: index }),
    ]
    .into_iter()
    .flatten()
    {
        apply_at_pose(&command, renderer, world, vfs, Some(&pose));
    }
    cache.insert(index, (id, pose));
}
