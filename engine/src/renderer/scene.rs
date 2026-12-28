use super::instancing::Mode;
use super::mesh::render_mesh;
use super::skinning::gpu;
use super::texture::{GpuTexture, load_from_vfs, upload_rgba};
use super::visibility::{self, Bounds};
use super::{materials, planar};
use crate::ecs::{MeshRenderer, SpriteRenderer, Transform, ViewVisibility};
use crate::vfs::{Vfs, VfsPath};
use bytemuck::{Pod, Zeroable};
use glam::{Mat3A, Quat, Vec3, Vec3A};
use std::{collections::HashMap, sync::Arc};
use wgpu::util::DeviceExt;

#[repr(C)]
#[derive(Copy, Clone, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub tex_coords: [f32; 2],
    pub normal: [f32; 3],
    pub color: [f32; 4],
}

impl Vertex {
    const ATTRIBS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x2,
        2 => Float32x3,
        3 => Float32x4,
    ];

    pub fn desc() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Self>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &Self::ATTRIBS,
        }
    }
}

pub struct TexturedQuad {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub bind_group: wgpu::BindGroup,
    pub shader_path: String,
}

pub struct SpriteDrawable {
    pub(super) uv_rect: [f32; 4],
    pub(super) feed: Option<String>,
    pub(super) feed_material: Option<wgpu::BindGroup>,
    pub(super) visibility: ViewVisibility,
    pub(super) bounds: Option<Bounds>,
    pub(super) cull: bool,
    pub(super) mode: Mode,
    pub(super) transform: Transform,
    pub bind_group: Arc<wgpu::BindGroup>,
    pub texture_path: String,
    pub shader_path: String,
}

fn in_view(visibility: ViewVisibility, has_feed: bool, secondary: bool) -> bool {
    if secondary {
        !has_feed && visibility != ViewVisibility::Main
    } else {
        visibility != ViewVisibility::Camera
    }
}

impl SpriteDrawable {
    pub(super) fn visible_in(&self, secondary: bool) -> bool {
        in_view(self.visibility, self.feed.is_some(), secondary)
    }
}

fn caster_stamp(casts: bool) -> u64 {
    // Unique for this transform and mesh, including replacement scenes.
    // A cached depth layer only stores these IDs, never old GPU buffers.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    if casts {
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    } else {
        0
    }
}

pub struct MeshDrawable {
    pub(super) array: Option<Arc<materials::Array>>,
    pub(super) instance_data: [f32; 4],
    pub(super) reflection: planar::Kind,
    pub(super) receiver: Option<Box<planar::Receiver>>,
    pub(super) revision: u64,
    pub(super) reflection_bounds: Option<Bounds>,
    pub(super) source_bounds: Option<Bounds>,
    geometry: Arc<planar::Source>,
    pub(super) mode: Mode,
    pub(super) shadow_stamp: u64,
    pub(super) world_bounds: Option<Bounds>,
    local_bounds: Option<Bounds>,
    pub(super) transform: Transform,
    source: Arc<Vec<Vertex>>,
    skin: Option<super::skinning::Binding>,
    deformation: Option<gpu::Instance>,
    dirty: bool,
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub batches: Arc<[MeshBatch]>,
    pub materials: Arc<[wgpu::BindGroup]>,
    pub texture_override: Option<Arc<wgpu::BindGroup>>,
    pub(super) panel_material: Option<wgpu::BindGroup>,
    pub(super) feed: Option<String>,
    pub(super) feed_material: Option<wgpu::BindGroup>,
    pub(super) visibility: ViewVisibility,
    mirrored: bool,
    pub texture_path: Option<String>,
    inline: Option<Arc<crate::ecs::MeshGeometry>>,
    pub mesh_path: String,
    pub scene_name: Option<String>,
    pub shader_path: String,
}

impl MeshDrawable {
    pub(super) fn skinned(&self) -> bool {
        self.skin.is_some()
    }
    pub(super) fn reflection_shader(&self) -> &str {
        if self.reflection == planar::Kind::Custom {
            &self.shader_path
        } else {
            ""
        }
    }
    pub(super) fn lods(&self) -> Option<&planar::Levels> {
        self.geometry.levels(self.mirrored)
    }
    pub(super) fn prepare_lods(&self, device: &wgpu::Device) -> Option<&planar::Levels> {
        self.geometry.prepare(
            device,
            &self.source,
            &self.batches,
            self.source_bounds?,
            self.mirrored,
        )
    }
    pub(super) fn visible_in(&self, secondary: bool) -> bool {
        in_view(self.visibility, self.feed.is_some(), secondary)
    }
}

pub struct MeshBatch {
    pub indices: std::ops::Range<u32>,
    pub material: usize,
    pub back_cull: bool,
}

struct CachedMesh {
    names: Vec<Option<String>>,
    bind_pose: Option<gpu::Input>,
    geometry: Arc<planar::Source>,
    bounds: Option<Bounds>,
    vertices: Arc<Vec<Vertex>>,
    index_buffers: [Option<wgpu::Buffer>; 2],
    local_buffer: Option<wgpu::Buffer>,
    batches: Arc<[MeshBatch]>,
    materials: Arc<[wgpu::BindGroup]>,
}

#[derive(Clone, Copy)]
struct ShaderFlags {
    mode: Mode,
    cull: bool,
    reflection: planar::Kind,
    atlas: bool,
    array: bool,
}

type MeshKey = (String, Option<String>, Option<String>);

pub struct Scene {
    cooked: materials::Resources,
    deformation: Option<gpu::Pipeline>,
    // Shader variants only change when drawables enter, leave or switch
    // visibility. The sample count and active feeds still vary at draw time.
    mesh_variants: std::sync::OnceLock<std::collections::HashSet<(String, bool, bool, bool)>>,
    pub(super) panes: std::collections::BTreeSet<u32>,
    pub(super) pending_reflection_meshes: std::collections::HashSet<u32>,
    /// Entity index → GPU sprite resources.
    pub entity_sprites: HashMap<u32, SpriteDrawable>,
    /// Entity index → GPU mesh resources.
    pub entity_meshes: HashMap<u32, MeshDrawable>,
    /// VFS path → parsed CPU-side mesh (avoids re-parsing on every transform change).
    mesh_cpu_cache: HashMap<MeshKey, CachedMesh>,
    mesh_uploads: wgpu::util::StagingBelt,
    // Identical overrides must bind the same material to share a draw.
    overrides: HashMap<String, std::sync::Weak<wgpu::BindGroup>>,
    modes: HashMap<String, ShaderFlags>,
    allow_culling: bool,
    allow_instancing: bool,
}

pub struct RenderContext<'a> {
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub bgl: &'a wgpu::BindGroupLayout,
}

pub struct SpriteUpdateTarget<'a> {
    pub entity_idx: u32,
    pub transform: &'a Transform,
    pub sprite: &'a SpriteRenderer,
}

pub struct MeshUpdateTarget<'a> {
    pub entity_idx: u32,
    pub transform: &'a Transform,
    pub mesh_renderer: &'a MeshRenderer,
}

impl Scene {
    pub fn new() -> Self {
        Scene {
            deformation: None,
            mesh_variants: Default::default(),
            panes: Default::default(),
            pending_reflection_meshes: Default::default(),
            entity_sprites: HashMap::new(),
            entity_meshes: HashMap::new(),
            mesh_cpu_cache: HashMap::new(),
            cooked: Default::default(),
            overrides: HashMap::new(),
            modes: HashMap::new(),
            allow_culling: std::env::var_os("WHATEVER_DISABLE_FRUSTUM_CULLING").is_none(),
            allow_instancing: std::env::var_os("WHATEVER_DISABLE_INSTANCING").is_none(),
            mesh_uploads: wgpu::util::StagingBelt::new(256 * 1024),
        }
    }

    fn shader_flags(&mut self, vfs: &dyn Vfs, shader: &str) -> anyhow::Result<ShaderFlags> {
        if let Some(flags) = self.modes.get(shader) {
            return Ok(*flags);
        }
        let path = VfsPath::parse(shader).ok_or_else(|| anyhow::anyhow!("invalid shader path"))?;
        let src = vfs.read(&path)?;
        let mode = if self.allow_instancing {
            Mode::from_source(&src)
        } else {
            Mode::Cpu
        };
        let flags = ShaderFlags {
            mode,
            cull: self.allow_culling && visibility::enabled(&src),
            reflection: planar::Kind::from_source(&src),
            atlas: materials::uses_atlas(&src),
            array: materials::uses_array(&src),
        };
        self.modes.insert(shader.to_owned(), flags);
        Ok(flags)
    }

    /// Keep pose updates CPU-only. Each camera uploads its visible sprites
    /// in bulk, after interpolation, culling and material resolution.
    pub fn update_sprite(
        &mut self,
        vfs: &dyn Vfs,
        target: SpriteUpdateTarget,
        ctx: RenderContext,
    ) -> anyhow::Result<()> {
        let SpriteUpdateTarget {
            entity_idx,
            transform,
            sprite,
        } = target;
        if let Some(quad) = self.entity_sprites.get_mut(&entity_idx)
            && quad.shader_path == sprite.shader
            && quad.texture_path == sprite.texture
        {
            quad.transform.clone_from(transform);
            if quad.feed != sprite.camera_feed {
                quad.feed.clone_from(&sprite.camera_feed);
                quad.feed_material = None;
            }
            quad.visibility = sprite.visibility;
            quad.bounds = sprite_bounds(transform, quad.cull || quad.feed.is_some());
            return Ok(());
        }
        let ShaderFlags {
            mode,
            cull,
            atlas,
            array,
            ..
        } = self.shader_flags(vfs, &sprite.shader)?;
        crate::cooking::validate_sprite(vfs, Some(&sprite.texture), &sprite.shader, array)?;
        let region = if atlas {
            self.cooked.sprite(&ctx, vfs, &sprite.texture)?
        } else {
            None
        };
        let mut uv_rect = [0., 0., 1., 1.];
        let bind_group = if let Some((binding, uv)) = region {
            uv_rect = uv;
            binding
        } else if let Some(binding) = self
            .overrides
            .get(&sprite.texture)
            .and_then(std::sync::Weak::upgrade)
        {
            binding
        } else {
            let tex = load_texture(ctx.device, ctx.queue, vfs, &sprite.texture)?;
            let binding = Arc::new(tex.bind_group(ctx.device, ctx.bgl));
            self.overrides
                .insert(sprite.texture.clone(), Arc::downgrade(&binding));
            binding
        };
        self.entity_sprites.insert(
            entity_idx,
            SpriteDrawable {
                uv_rect,
                feed: sprite.camera_feed.clone(),
                feed_material: None,
                visibility: sprite.visibility,
                mode,
                cull,
                bounds: sprite_bounds(transform, cull || sprite.camera_feed.is_some()),
                transform: transform.clone(),
                bind_group,
                texture_path: sprite.texture.clone(),
                shader_path: sprite.shader.clone(),
            },
        );
        Ok(())
    }

    pub fn remove_sprite(&mut self, entity_idx: u32) {
        self.entity_sprites.remove(&entity_idx);
    }

    /// Create or update the mesh drawable for `entity_idx`.
    ///
    /// Instanced shaders share immutable geometry. Other shaders receive
    /// world-space vertices baked at upload time for the final sampled pose.
    pub fn update_mesh(
        &mut self,
        vfs: &dyn Vfs,
        target: MeshUpdateTarget,
        ctx: RenderContext,
    ) -> anyhow::Result<()> {
        let RenderContext { device, queue, bgl } = ctx;
        let MeshUpdateTarget {
            entity_idx,
            transform,
            mesh_renderer,
        } = target;

        let ShaderFlags {
            mode,
            cull: culling,
            reflection,
            array,
            atlas,
        } = self.shader_flags(vfs, &mesh_renderer.shader)?;
        anyhow::ensure!(!atlas, "sprite atlas directive used on a mesh");
        anyhow::ensure!(
            !array || mesh_renderer.camera_feed.is_none(),
            "camera feeds require a 2D material"
        );
        let mirrored = transform.scale.iter().product::<f32>() < 0.0;
        let casts = mesh_renderer.cast_shadows && mesh_renderer.visibility == ViewVisibility::Both;
        if let Some(drawable) = self.entity_meshes.get_mut(&entity_idx)
            && drawable.mesh_path == mesh_renderer.mesh
            && drawable.scene_name == mesh_renderer.scene
            && drawable.texture_path == mesh_renderer.texture
            && drawable.mirrored == mirrored
            && drawable.mode == mode
            && drawable.shader_path == mesh_renderer.shader
            && drawable.reflection == reflection
            && match (&drawable.inline, &mesh_renderer.geometry) {
                (None, None) => true,
                (Some(old), Some(new)) => {
                    Arc::ptr_eq(old, new)
                        || (mode == Mode::Cpu
                            && old.vertices.len() == new.vertices.len()
                            && old.double_sided == new.double_sided
                            && old.indices == new.indices)
                }
                _ => false,
            }
        {
            // Deforming a fixed topology only replaces the vertex upload. Keep
            // the index buffer, materials and pipelines alive across edits.
            if let (Some(old), Some(new)) = (&drawable.inline, &mesh_renderer.geometry)
                && !Arc::ptr_eq(old, new)
            {
                let mut vertices = super::mesh::inline_vertices(new);
                if array {
                    // Inline geometry supplies positions/UVs/normals only. Preserve
                    // the layer chosen for this same material on the first frame.
                    for (dst, src) in vertices.iter_mut().zip(drawable.source.iter()) {
                        dst.color = src.color;
                    }
                }
                drawable.source = Arc::new(vertices);
                drawable.geometry = Arc::new(planar::Source::new(new.indices.clone(), Vec::new()));
                drawable.inline = Some(new.clone());
                drawable.source_bounds = Bounds::from_vertices(&drawable.source);
                drawable.local_bounds = drawable.source_bounds.filter(|_| culling);
                drawable.reflection_bounds =
                    drawable.source_bounds.and_then(|b| b.transform(transform));
                drawable.world_bounds = drawable.reflection_bounds.filter(|_| culling);
                drawable.dirty = true;
                drawable.revision = drawable.revision.wrapping_add(1);
                drawable.shadow_stamp = caster_stamp(casts);
                if !self.panes.is_empty() {
                    self.pending_reflection_meshes.insert(entity_idx);
                }
            }
            drawable.instance_data = mesh_renderer.instance_data.unwrap_or_default();
            if drawable.feed != mesh_renderer.camera_feed {
                drawable.feed.clone_from(&mesh_renderer.camera_feed);
                drawable.feed_material = None;
            }
            if drawable.visibility != mesh_renderer.visibility {
                drawable.visibility = mesh_renderer.visibility;
                self.mesh_variants.take();
            }
            if (drawable.shadow_stamp != 0) != casts || drawable.transform != *transform {
                drawable.shadow_stamp = caster_stamp(casts);
            }
            if drawable.transform != *transform {
                drawable.transform.clone_from(transform);
                drawable.revision = drawable.revision.wrapping_add(1);
                drawable.reflection_bounds =
                    drawable.source_bounds.and_then(|b| b.transform(transform));
                drawable.world_bounds = drawable.reflection_bounds.filter(|_| culling);
                drawable.dirty = mode == Mode::Cpu;
            }
            return Ok(());
        }

        // Procedural objects have an entity lifetime. Never put successive edits
        // into the VFS asset cache or alias two objects that share a fallback.
        let material = materials::resolve(
            vfs,
            mesh_renderer.texture.as_deref(),
            &mesh_renderer.shader,
            array,
        )?;
        // Arrays may encode glTF slot indices and merge compatible batches.
        // Ordinary image and slot swaps share the original geometry buffers.
        let variant = material
            .filter(|m| m.array())
            .and(mesh_renderer.texture.clone());
        let key = (
            mesh_renderer.mesh.clone(),
            mesh_renderer.scene.clone(),
            variant,
        );
        let mut transient = None;
        if mesh_renderer.geometry.is_some() || !self.mesh_cpu_cache.contains_key(&key) {
            let mut cpu = if let Some(data) = &mesh_renderer.geometry {
                super::mesh::CpuMesh::inline(data)?
            } else {
                render_mesh(vfs, &mesh_renderer.mesh, mesh_renderer.scene.as_deref())
                    .map_err(|e| anyhow::anyhow!("load mesh '{}': {e:#}", mesh_renderer.mesh))?
            };
            let limit = device.limits().max_buffer_size;
            anyhow::ensure!(
                (cpu.vertices.len() as u64) * std::mem::size_of::<Vertex>() as u64 <= limit
                    && (cpu.indices.len() as u64) * 4 <= limit,
                "model geometry exceeds device buffer limit"
            );
            let mut materials = Vec::new();
            // Array draws (including their basic reflection) never bind the
            // model's separate base-color images. Avoid one GPU allocation per slot.
            for m in cpu.materials.iter().filter(|_| !array) {
                let (width, height) = m.color.dimensions();
                anyhow::ensure!(
                    width.max(height) <= device.limits().max_texture_dimension_2d,
                    "base-color image exceeds GPU texture limit"
                );
                let texture = upload_rgba(
                    device,
                    queue,
                    &m.color,
                    (width, height),
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                    m.wrap,
                    wgpu::FilterMode::Linear,
                );
                materials.push(texture.bind_group(device, bgl));
            }
            if let Some(mat) = material {
                materials::map_layers(&mut cpu, mat)?;
            }
            let batches = materials::batches(&cpu, array);
            let entry = CachedMesh {
                names: cpu.materials.iter().map(|m| m.name.clone()).collect(),
                bind_pose: None,
                bounds: Bounds::from_vertices(&cpu.vertices),
                vertices: Arc::new(cpu.vertices),
                geometry: Arc::new(planar::Source::new(cpu.indices, cpu.skins)),
                index_buffers: [None, None],
                local_buffer: None,
                batches,
                materials: materials.into(),
            };
            if mesh_renderer.geometry.is_some() {
                transient = Some(entry);
            } else {
                self.mesh_cpu_cache.insert(key.clone(), entry);
            }
        }

        let cached = transient
            .as_mut()
            .or_else(|| self.mesh_cpu_cache.get_mut(&key))
            .expect("just inserted");
        if mode == Mode::Cpu && cached.bind_pose.is_none() && !cached.geometry.skins.is_empty() {
            cached.bind_pose = gpu::Input::new(device, &cached.vertices, &cached.geometry.skins);
        }
        let vertex_buffer = if mode == Mode::Cpu {
            let mut transformed = cached.vertices.as_ref().clone();
            bake(&cached.vertices, transform, &mut transformed);
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("mesh_vb"),
                contents: bytemuck::cast_slice(&transformed),
                usage: wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::COPY_DST
                    | if !cached.geometry.skins.is_empty() {
                        // Temporal reconstruction retains the prior deformed
                        // positions on the GPU only when a consumer is active.
                        wgpu::BufferUsages::COPY_SRC
                    } else {
                        wgpu::BufferUsages::empty()
                    }
                    | if cached.bind_pose.is_some() {
                        wgpu::BufferUsages::STORAGE
                    } else {
                        wgpu::BufferUsages::empty()
                    },
            })
        } else {
            cached
                .local_buffer
                .get_or_insert_with(|| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("shared local mesh"),
                        contents: bytemuck::cast_slice(&cached.vertices),
                        usage: wgpu::BufferUsages::VERTEX,
                    })
                })
                .clone()
        };
        let index_buffer = cached.index_buffers[usize::from(mirrored)]
            .get_or_insert_with(|| {
                let mut reversed;
                let indices = if mirrored {
                    reversed = cached.geometry.indices.clone();
                    for tri in reversed.as_chunks_mut::<3>().0 {
                        tri.swap(1, 2);
                    }
                    &reversed
                } else {
                    &cached.geometry.indices
                };
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("mesh_ib"),
                    contents: bytemuck::cast_slice(indices),
                    usage: wgpu::BufferUsages::INDEX,
                })
            })
            .clone();
        let mut bindings = cached.materials.clone();
        let mut array_binding = None;
        let texture_override = if let (Some(mat), Some(path)) = (material, &mesh_renderer.texture) {
            if mat.array() {
                array_binding = Some(self.cooked.array(&ctx, vfs, path, mat)?);
            } else {
                bindings =
                    self.cooked
                        .slots(&ctx, vfs, path, mat, &cached.names, &cached.materials)?;
            }
            None
        } else if let Some(path) = &mesh_renderer.texture {
            if let Some(binding) = self.overrides.get(path).and_then(std::sync::Weak::upgrade) {
                Some(binding)
            } else {
                let texture = load_texture(device, queue, vfs, path)?;
                let binding = Arc::new(texture.bind_group(device, bgl));
                self.overrides
                    .insert(path.clone(), Arc::downgrade(&binding));
                Some(binding)
            }
        } else {
            None
        };
        let receiver = if reflection == planar::Kind::Glass {
            if self.panes.is_empty() {
                self.pending_reflection_meshes
                    .extend(self.entity_meshes.keys());
            }
            self.panes.insert(entity_idx);
            Some(Box::default())
        } else {
            self.panes.remove(&entity_idx);
            if reflection.reflects() && !self.panes.is_empty() {
                self.pending_reflection_meshes.insert(entity_idx);
            }
            None
        };
        let bounds = cached.bounds.and_then(|b| b.transform(transform));
        let deformation = cached
            .bind_pose
            .as_ref()
            .filter(|_| mode == Mode::Cpu)
            .map(|input| {
                self.deformation
                    .get_or_insert_with(|| gpu::Pipeline::new(device))
                    .bind(device, input, &vertex_buffer)
            });
        self.mesh_variants.take();
        self.entity_meshes.insert(
            entity_idx,
            MeshDrawable {
                instance_data: mesh_renderer.instance_data.unwrap_or_default(),
                reflection,
                receiver,
                geometry: cached.geometry.clone(),
                revision: 0,
                source_bounds: cached.bounds,
                reflection_bounds: bounds,
                mode,
                shadow_stamp: caster_stamp(casts),
                local_bounds: cached.bounds.filter(|_| culling),
                world_bounds: bounds.filter(|_| culling),
                transform: transform.clone(),
                source: cached.vertices.clone(),
                deformation,
                skin: if mode == Mode::Cpu {
                    super::skinning::Binding::new(&cached.geometry.skins)
                } else {
                    None
                },
                dirty: false,
                vertex_buffer,
                index_buffer,
                batches: cached.batches.clone(),
                array: array_binding,
                materials: bindings,
                texture_override,
                panel_material: None,
                feed: mesh_renderer.camera_feed.clone(),
                feed_material: None,
                visibility: mesh_renderer.visibility,
                mirrored,
                texture_path: mesh_renderer.texture.clone(),
                inline: mesh_renderer.geometry.clone(),
                mesh_path: mesh_renderer.mesh.clone(),
                scene_name: mesh_renderer.scene.clone(),
                shader_path: mesh_renderer.shader.clone(),
            },
        );
        Ok(())
    }

    pub fn remove_mesh(&mut self, entity_idx: u32) {
        if self.entity_meshes.remove(&entity_idx).is_some() {
            self.mesh_variants.take();
        }
        self.pending_reflection_meshes.remove(&entity_idx);
        self.panes.remove(&entity_idx);
    }

    pub(super) fn mesh_variants(&self, msaa: u32) -> impl Iterator<Item = (&str, bool, bool, u32)> {
        self.mesh_variants
            .get_or_init(|| {
                self.entity_meshes
                    .values()
                    .flat_map(|d| {
                        let main = d.visible_in(false);
                        d.batches.iter().map(move |b| {
                            (
                                d.shader_path.as_str(),
                                b.back_cull,
                                d.mode != Mode::Cpu,
                                main,
                            )
                        })
                    })
                    .collect::<std::collections::HashSet<_>>()
                    .into_iter()
                    .map(|(path, cull, instanced, main)| (path.to_owned(), cull, instanced, main))
                    .collect()
            })
            .iter()
            .map(move |(path, cull, instanced, main)| {
                (
                    path.as_str(),
                    *cull,
                    *instanced,
                    if *main { msaa } else { 1 },
                )
            })
    }

    pub(super) fn sync_skins(&mut self, world: &crate::ecs::World) {
        for (&idx, mesh) in &mut self.entity_meshes {
            if let Some(skin) = &mut mesh.skin {
                if skin.update(world, idx) {
                    mesh.dirty = true;
                    mesh.revision = mesh.revision.wrapping_add(1);
                    mesh.shadow_stamp = caster_stamp(mesh.shadow_stamp != 0);
                }
                if mesh.dirty {
                    mesh.reflection_bounds = mesh
                        .source_bounds
                        .and_then(|bounds| bounds.include_poses(&mesh.transform, skin.poses()));
                    mesh.world_bounds = mesh
                        .reflection_bounds
                        .filter(|_| mesh.local_bounds.is_some());
                }
            }
        }
    }

    /// Stage moving meshes together; only the last pose before this draw reaches the GPU.
    pub(super) fn upload_meshes(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        device: &wgpu::Device,
        camera: &visibility::Frustum,
        feeds: &[visibility::Frustum],
        reflected: &std::collections::HashSet<u32>,
        timer: Option<&super::timestamps::Timestamps>,
    ) -> Uploads {
        let mut uploads = Uploads::default();
        let mut jobs = Vec::new();
        let end = timer.and_then(|t| t.command(encoder, super::GpuStage::Upload, ""));
        if self.overrides.len() > self.entity_meshes.len() + self.entity_sprites.len() {
            self.overrides
                .retain(|_, binding| binding.strong_count() > 0);
        }
        self.mesh_uploads.recall();
        for (&idx, mesh) in &mut self.entity_meshes {
            // Defer skinning and staging until the current pose can
            // contribute. Keep the dirty bit even if the actor stops moving.
            // Off-screen casters may still be visible in a shadow camera.
            if mesh.dirty
                && mesh.shadow_stamp == 0
                && !reflected.contains(&idx)
                && !(mesh.visible_in(false) && camera.contains(mesh.world_bounds)
                    || mesh.visible_in(true) && feeds.iter().any(|f| f.contains(mesh.world_bounds)))
            {
                continue;
            }
            if std::mem::take(&mut mesh.dirty) {
                let vertices = &mesh.source;
                if let (Some(job), Some(skin)) = (&mesh.deformation, &mesh.skin) {
                    let bytes = job.stage(
                        &mut self.mesh_uploads,
                        encoder,
                        device,
                        skin,
                        &mesh.transform,
                    );
                    uploads.count += 1;
                    uploads.bytes += bytes;
                    uploads.palette_bytes += bytes;
                    uploads.skinned_vertices += vertices.len() as u64;
                    jobs.push(job);
                    continue;
                }
                let bytes = std::mem::size_of_val(vertices.as_slice()) as u64;
                if let Some(size) = wgpu::BufferSize::new(bytes) {
                    uploads.count += 1;
                    uploads.bytes += bytes;
                    let mut view = self.mesh_uploads.write_buffer(
                        encoder,
                        &mesh.vertex_buffer,
                        0,
                        size,
                        device,
                    );
                    let out = bytemuck::cast_slice_mut(&mut view);
                    if let Some(skin) = &mesh.skin {
                        skin.bake(vertices, &mesh.transform, out);
                    } else {
                        bake(vertices, &mesh.transform, out);
                    }
                }
            }
        }
        self.mesh_uploads.finish();
        if let Some(t) = timer {
            t.end_command(encoder, end);
        }
        uploads.dispatches = jobs.len() as u32;
        if let Some(pipeline) = &self.deformation {
            pipeline.encode(encoder, &jobs, timer);
        }
        uploads
    }
}

#[derive(Default)]
pub(super) struct Uploads {
    pub count: u32,
    pub bytes: u64,
    pub dispatches: u32,
    pub palette_bytes: u64,
    pub skinned_vertices: u64,
}

// --- helpers -----------------------------------------------------------------

fn sprite_bounds(transform: &Transform, enabled: bool) -> Option<Bounds> {
    if !enabled {
        return None;
    }
    Bounds {
        center: Vec3A::ZERO,
        radius: Vec3A::new(0.5, 0., 0.5),
    }
    .transform(transform)
}

/// Build the four vertices of a textured quad from a `Transform`.
pub(super) fn build_vertices(transform: &Transform) -> [Vertex; 4] {
    let origin = Vec3::from(transform.position);
    let [sx, _, sz] = transform.scale;
    let hw = sx * 0.5;
    let hd = sz * 0.5;
    let [qx, qy, qz, qw] = transform.rotation;
    let rot = Quat::from_xyzw(qx, qy, qz, qw);

    // The sprite lies in the XZ plane; its face normal is +Z in local space.
    let baked_normal = (rot * Vec3::Z).to_array();

    let corners = [
        Vec3::new(-hw, 0.0, -hd),
        Vec3::new(hw, 0.0, -hd),
        Vec3::new(hw, 0.0, hd),
        Vec3::new(-hw, 0.0, hd),
    ]
    .map(|c| (rot * c + origin).to_array());

    [
        Vertex {
            color: [1.; 4],
            position: corners[0],
            tex_coords: [0.0, 1.0],
            normal: baked_normal,
        },
        Vertex {
            color: [1.; 4],
            position: corners[1],
            tex_coords: [1.0, 1.0],
            normal: baked_normal,
        },
        Vertex {
            color: [1.; 4],
            position: corners[2],
            tex_coords: [1.0, 0.0],
            normal: baked_normal,
        },
        Vertex {
            color: [1.; 4],
            position: corners[3],
            tex_coords: [0.0, 0.0],
            normal: baked_normal,
        },
    ]
}

/// Precompute the linear and inverse-transpose parts once per changed pose.
pub(super) fn bake(source: &[Vertex], transform: &Transform, out: &mut [Vertex]) {
    let origin = Vec3A::from_array(transform.position);
    let scale = Vec3A::from_array(transform.scale);
    let rotation = Mat3A::from_quat(Quat::from_array(transform.rotation));
    let linear = Mat3A::from_cols(
        rotation.x_axis * scale.x,
        rotation.y_axis * scale.y,
        rotation.z_axis * scale.z,
    );
    let inverse = scale.recip();
    for (dst, v) in out.iter_mut().zip(source) {
        *dst = Vertex {
            position: (linear * Vec3A::from_array(v.position) + origin).to_array(),
            normal: (rotation * (Vec3A::from_array(v.normal) * inverse))
                .normalize_or_zero()
                .to_array(),
            ..*v
        };
    }
}

fn load_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    vfs: &dyn Vfs,
    texture_path: &str,
) -> anyhow::Result<GpuTexture> {
    if texture_path.is_empty() {
        return Ok(super::texture::create_from_pixels(
            device, queue, &[255; 4], 1, 1,
        ));
    }
    let vfs_path = VfsPath::parse(texture_path)
        .ok_or_else(|| anyhow::anyhow!("invalid VFS texture path: {texture_path}"))?;
    load_from_vfs(device, queue, vfs, &vfs_path)
}

impl Default for Scene {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_screens_never_recur_and_first_person_meshes_stay_separate() {
        use ViewVisibility::*;
        assert!(in_view(Both, false, false) && in_view(Both, false, true));
        assert!(in_view(Main, false, false) && !in_view(Main, false, true));
        assert!(in_view(Camera, false, true) && !in_view(Camera, false, false));
        assert!(in_view(Both, true, false));
        assert!(!in_view(Both, true, true) && !in_view(Camera, true, true));
    }
    #[test]
    fn unit_sprite_and_bounds_match_rotated_and_mirrored_cpu_quads() {
        let local = build_vertices(&Transform::default());
        let rotation = Quat::from_rotation_x(0.7) * Quat::from_rotation_y(0.3);
        for scale in [[3., 1., -4.], [-1., 1., 3.], [1., 0., 0.]] {
            let pose = Transform {
                position: [-31., 1.2, 22.],
                rotation: rotation.to_array(),
                scale,
            };
            let vertices = build_vertices(&pose);
            let bounds = sprite_bounds(&pose, true).expect("finite sprite");
            let expected = Bounds::from_vertices(&vertices).expect("finite corners");
            assert!(bounds.center.abs_diff_eq(expected.center, 1e-5));
            assert!(bounds.radius.abs_diff_eq(expected.radius, 1e-5));
            assert!(sprite_bounds(&pose, false).is_none());
            for (unit, cpu) in local.iter().zip(vertices) {
                let position = Vec3::from_array(pose.position)
                    + rotation * (Vec3::from_array(unit.position) * Vec3::from_array(scale));
                assert!(Vec3::from_array(cpu.position).abs_diff_eq(position, 1e-5));
                assert_eq!(unit.tex_coords, cpu.tex_coords);
            }
        }
    }

    #[test]
    fn upload_preserves_material_and_inverse_transpose_normals() {
        let v = Vertex {
            position: [1., 2., 3.],
            normal: [0.6, 0.8, 0.],
            tex_coords: [0.5, 0.75],
            color: [0.1, 0.2, 0.3, 1.],
        };
        let rotation = Quat::from_rotation_y(0.7);
        for scale in [[1., 1., 1.], [-2., 3., 1.], [0., 3., 2.]] {
            let pose = Transform {
                scale,
                position: [-1., 2., 4.],
                rotation: rotation.to_array(),
            };
            let mut out = [v];
            bake(&[v], &pose, &mut out);
            let scale = Vec3::from_array(scale);
            let position =
                rotation * (scale * Vec3::from_array(v.position)) + Vec3::from_array(pose.position);
            let normal = (rotation * (Vec3::from_array(v.normal) / scale)).normalize_or_zero();
            assert!(Vec3::from_array(out[0].position).abs_diff_eq(position, 1e-5));
            assert!(Vec3::from_array(out[0].normal).abs_diff_eq(normal, 1e-5));
            assert_eq!(out[0].tex_coords, v.tex_coords);
            assert_eq!(out[0].color, v.color);
        }
    }
}
