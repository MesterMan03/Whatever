//! Renderer-local residency. Only the newest world crosses the simulation boundary.
//! Bind groups and pipelines survive data writes and skipped snapshots.
use super::{
    Graphics,
    memory::{Memory, PAGE},
    pipeline::{Compiled, Target, checked},
    spec::*,
    state::{DispatchJob, Owner, Resource},
};
use crate::ecs::ViewVisibility;
use crate::renderer::{GpuStage, Work as Metrics, gpu, scene::Uploads, timestamps::Timestamps};
use anyhow::{Context, Result};
use std::{collections::BTreeMap, ops::Range, sync::Arc};

enum Asset {
    Buffer(wgpu::Buffer),
    Image(wgpu::Texture, wgpu::TextureView),
    Sampler(wgpu::Sampler),
}
impl Asset {
    fn new(device: &wgpu::Device, spec: &Spec) -> Result<Self> {
        Ok(match spec {
            Spec::Buffer { size } => Self::Buffer(gpu::buffer(
                device,
                "graphics data",
                u64::from(*size),
                wgpu::BufferUsages::INDEX
                    | wgpu::BufferUsages::VERTEX
                    | wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_SRC,
            )),
            Spec::Texture(i) | Spec::Target(i) => {
                let size = [i.width, i.height];
                let desc = if matches!(spec, Spec::Texture(_)) {
                    let mut image = gpu::Image::writable(size, i.format.into());
                    image.layers = i.layers;
                    image.mip_levels = i.mip_levels;
                    image
                } else {
                    let mut image = gpu::Image::target(size, i.format.into(), 1, true);
                    if matches!(i.format, Format::Rgba8Unorm | Format::Rgba8UnormSrgb) {
                        image.usage |= wgpu::TextureUsages::COPY_SRC;
                    }
                    image
                };
                let texture = desc.create(device, "graphics image", &[]);
                let view = texture.create_view(&Default::default());
                Self::Image(texture, view)
            }
            Spec::Sampler {
                filter,
                address,
                anisotropy,
                compare,
            } => {
                let mode = address.unwrap_or(Address::ClampToEdge).into();
                let filter = filter.unwrap_or(Filter::Nearest).into();
                Self::Sampler(device.create_sampler(&wgpu::SamplerDescriptor {
                    address_mode_u: mode,
                    address_mode_v: mode,
                    min_filter: filter,
                    mag_filter: filter,
                    mipmap_filter: filter,
                    anisotropy_clamp: anisotropy.unwrap_or(1),
                    compare: compare.map(Into::into),
                    ..Default::default()
                }))
            }
            _ => anyhow::bail!("expected graphics resource"),
        })
    }
    fn binding(&self) -> wgpu::BindingResource<'_> {
        match self {
            Self::Buffer(b) => b.as_entire_binding(),
            Self::Image(_, view) => wgpu::BindingResource::TextureView(view),
            Self::Sampler(s) => wgpu::BindingResource::Sampler(s),
        }
    }
    fn upload(
        &self,
        queue: &wgpu::Queue,
        prev: Option<&Memory>,
        data: &Memory,
        stats: &mut Uploads,
    ) {
        let mut send = |area: Option<Region>, bytes: &[u8]| {
            match self {
                Self::Buffer(b) => queue.write_buffer(b, u64::from(area.map_or(0, |r| r.x)), bytes),
                Self::Image(t, _) if t.mip_level_count() > 1 || t.depth_or_array_layers() > 1 => {
                    // The validation path accepts complete, tightly packed images only.
                    // Within each mip, concatenate all layers in array-index order.
                    let layers = t.depth_or_array_layers();
                    let bpp = t.format().block_copy_size(None).unwrap_or(4);
                    let mut offset = 0;
                    for mip_level in 0..t.mip_level_count() {
                        let width = (t.width() >> mip_level).max(1);
                        let height = (t.height() >> mip_level).max(1);
                        let end = offset + (bpp * width * height * layers) as usize;
                        // On Xbox, the DX12 copy footprint for every array slice must
                        // start on a 512-byte boundary. A 256-byte pitch and an odd
                        // height (including the last mip) can violate that requirement.
                        // Give those slices their own staging allocation at offset zero.
                        let slices = if cfg!(target_vendor = "uwp") && height % 2 != 0 {
                            1
                        } else {
                            layers
                        };
                        let chunk = ((end - offset) / layers as usize) * slices as usize;
                        for (index, pixels) in bytes[offset..end].chunks_exact(chunk).enumerate() {
                            queue.write_texture(
                                wgpu::TexelCopyTextureInfo {
                                    texture: t,
                                    mip_level,
                                    origin: wgpu::Origin3d {
                                        x: 0,
                                        y: 0,
                                        z: index as u32 * slices,
                                    },
                                    aspect: wgpu::TextureAspect::All,
                                },
                                pixels,
                                wgpu::TexelCopyBufferLayout {
                                    offset: 0,
                                    bytes_per_row: Some(bpp * width),
                                    rows_per_image: Some(height),
                                },
                                wgpu::Extent3d {
                                    width,
                                    height,
                                    depth_or_array_layers: slices,
                                },
                            );
                        }
                        offset = end;
                    }
                }
                Self::Image(t, _) => {
                    let (origin, size) = area.map_or(([0, 0], [t.width(), t.height()]), |r| {
                        ([r.x, r.y], [r.width, r.height])
                    });
                    gpu::write_image(queue, t, origin, size, bytes)
                }
                _ => return,
            }
            stats.bytes += bytes.len() as u64;
            stats.count += 1;
        };
        let same_base = match (prev.and_then(|m| m.base.as_ref()), &data.base) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if !same_base && let Some(base) = &data.base {
            send(None, base)
        }
        let skip = prev.filter(|_| same_base).map_or(0, |p| {
            p.edits
                .iter()
                .zip(&data.edits)
                .take_while(|((_, a), (_, b))| Arc::ptr_eq(a, b))
                .count()
        });
        for (r, bytes) in &data.edits[skip..] {
            send(Some(*r), bytes)
        }
        for (i, page) in data.pages.iter().enumerate() {
            let Some(bytes) = page else { continue };
            if same_base
                && prev
                    .and_then(|m| m.pages.get(i))
                    .and_then(Option::as_ref)
                    .is_some_and(|p| Arc::ptr_eq(p, bytes))
            {
                continue;
            }
            send(
                Some(Region {
                    x: (i * PAGE) as u32,
                    y: 0,
                    width: bytes.len() as u32,
                    height: 1,
                }),
                bytes,
            )
        }
    }
}

struct Batch {
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
    buffers: Vec<wgpu::Buffer>,
    elements: Range<u32>,
    indices: Option<(wgpu::Buffer, wgpu::IndexFormat, i32)>,
    instances: Range<u32>,
    triangles: u64,
}

fn metrics(draws: &[Batch]) -> Metrics {
    Metrics {
        draws: draws.len() as u32,
        instances: draws.iter().map(|d| d.instances.len() as u32).sum(),
        triangles: draws.iter().map(|d| d.triangles).sum(),
    }
}
enum Work {
    Scene {
        visibility: ViewVisibility,
        draws: Vec<Batch>,
        feed_variant: Option<Vec<Batch>>,
    },
    Offscreen {
        color: Option<(wgpu::TextureView, wgpu::Color)>,
        msaa: Option<wgpu::TextureView>,
        depth: Option<(wgpu::TextureView, f32)>,
        draws: Vec<Batch>,
    },
    Compute(wgpu::ComputePipeline, wgpu::BindGroup, [u32; 3]),
}
struct Task {
    work: Work,
    enabled: bool,
    manual: bool,
    rendered: Option<u64>,
    revision: u64,
}

#[derive(Default)]
struct Cache {
    assets: BTreeMap<Id, Asset>,
    // A render pass can swap LOD draw lists without reallocating its attachments.
    multisample: BTreeMap<Id, (wgpu::TextureView, wgpu::TextureView)>,
    pipelines: BTreeMap<Id, Compiled>,
    tasks: BTreeMap<Id, Task>,
    surfaces: BTreeMap<String, wgpu::BindGroup>,
}

fn group(
    device: &wgpu::Device,
    program: &Compiled,
    assets: &BTreeMap<Id, Asset>,
    bindings: &[Id],
) -> Result<wgpu::BindGroup> {
    let entries = bindings
        .iter()
        .enumerate()
        .map(|(index, id)| {
            Ok(wgpu::BindGroupEntry {
                binding: index as u32,
                resource: assets
                    .get(id)
                    .context("missing graphics binding")?
                    .binding(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    checked(device, || {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("graphics inputs"),
            layout: &program.group,
            entries: &entries,
        })
    })
}
impl Cache {
    fn batch<'a>(
        &mut self,
        device: &wgpu::Device,
        owner: &Owner,
        draw: &'a Draw,
        target: Target,
        groups: &mut std::collections::HashMap<(Id, &'a [Id]), wgpu::BindGroup>,
    ) -> Result<Batch> {
        let Spec::Pipeline(p) = owner.rows[&draw.pipeline].spec.as_ref() else {
            anyhow::bail!("invalid draw")
        };
        let program = self
            .pipelines
            .get_mut(&draw.pipeline)
            .context("missing render pipeline")?;
        let pipeline = program.render(
            device,
            p,
            target,
            draw.indices.as_ref().map(Indices::format),
        )?;
        // Draws often vary only in their geometry. Share immutable groups
        // within this preparation so the cache cannot outlive an asset.
        let group = match groups.entry((draw.pipeline, &draw.bindings)) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::hash_map::Entry::Vacant(entry) => entry
                .insert(group(device, program, &self.assets, &draw.bindings)?)
                .clone(),
        };
        let buffer = |id: &Id| match self.assets.get(id) {
            Some(Asset::Buffer(b)) => Ok(b.clone()),
            _ => anyhow::bail!("missing graphics buffer"),
        };
        let buffers = draw.buffers.iter().map(buffer).collect::<Result<_>>()?;
        let (elements, indices) = if let Some(i) = &draw.indices {
            (
                i.first..i.first + i.count,
                Some((buffer(&i.buffer)?, i.format(), i.base_vertex)),
            )
        } else {
            (
                draw.first_vertex
                    ..draw.first_vertex + draw.vertex_count.context("missing vertex count")?,
                None,
            )
        };
        let triangles = match p.topology.unwrap_or(Topology::TriangleList) {
            Topology::TriangleList => elements.len() / 3,
            Topology::TriangleStrip => elements.len().saturating_sub(2),
            _ => 0,
        };
        Ok(Batch {
            triangles: triangles as u64 * u64::from(draw.instance_count),
            pipeline,
            group,
            buffers,
            elements,
            indices,
            instances: draw.first_instance..draw.first_instance + draw.instance_count,
        })
    }
    fn attachment(&self, id: Id) -> Result<(wgpu::TextureFormat, wgpu::TextureView)> {
        let Some(Asset::Image(t, v)) = self.assets.get(&id) else {
            anyhow::bail!("missing render attachment")
        };
        Ok((t.format(), v.clone()))
    }
    fn prepare(
        &mut self,
        device: &wgpu::Device,
        [camera, material, lighting]: [&wgpu::BindGroupLayout; 3],
        main: Target,
        owner: &Owner,
        id: Id,
        r: &Resource,
    ) -> Result<()> {
        let (work, update) = match &*r.spec {
            Spec::RenderPass(p) => {
                let color = p.color.map(|i| self.attachment(i)).transpose()?;
                let mut depth = p.depth.map(|i| self.attachment(i)).transpose()?;
                let mut msaa = None;
                if p.samples == 4 {
                    let resolve = p.color.context("missing resolve target")?;
                    let Some(Asset::Image(t, _)) = self.assets.get(&resolve) else {
                        anyhow::bail!("missing resolve image")
                    };
                    let attachment = |format| {
                        gpu::Image::target([t.width(), t.height()], format, 4, false)
                            .create(device, "graphics MSAA", &[])
                            .create_view(&Default::default())
                    };
                    let z = wgpu::TextureFormat::Depth32Float;
                    let (c, d) = match self.multisample.entry(id) {
                        std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::btree_map::Entry::Vacant(e) => {
                            e.insert(checked(device, || (attachment(t.format()), attachment(z)))?)
                        }
                    };
                    msaa = Some(c.clone());
                    depth = Some((z, d.clone()));
                }
                let visibility = p.visibility.unwrap_or(ViewVisibility::Main);
                // Named feeds share the output format and have single-sample depth.
                // Reuse screen draws when compatible, including their bind groups.
                let feed = Target { samples: 1, ..main };
                let target = if visibility == ViewVisibility::Camera {
                    feed
                } else if p.main() {
                    main
                } else {
                    Target {
                        color: color.as_ref().map(|a| a.0),
                        depth: depth.as_ref().map(|a| a.0),
                        samples: p.samples,
                    }
                };
                let mut groups = std::collections::HashMap::new();
                let mut batches = |target| {
                    p.draws
                        .iter()
                        .map(|draw| self.batch(device, owner, draw, target, &mut groups))
                        .collect::<Result<Vec<_>>>()
                };
                let draws = batches(target)?;
                let work = if p.main() {
                    Work::Scene {
                        visibility,
                        draws,
                        feed_variant: (visibility == ViewVisibility::Both && main != feed)
                            .then(|| batches(feed))
                            .transpose()?,
                    }
                } else {
                    let [r, g, b, a] = p.clear_color.unwrap_or([0.; 4]).map(f64::from);
                    Work::Offscreen {
                        color: color.map(|(_, v)| (v, wgpu::Color { r, g, b, a })),
                        msaa,
                        depth: depth.map(|(_, v)| (v, p.clear_depth.unwrap_or(1.))),
                        draws,
                    }
                };
                (work, p.update)
            }
            Spec::ComputePass(p) => {
                let program = self
                    .pipelines
                    .get(&p.pipeline)
                    .context("missing compute pipeline")?;
                let inputs = group(device, program, &self.assets, &p.bindings)?;
                (
                    Work::Compute(program.compute()?, inputs, p.groups),
                    p.update,
                )
            }
            Spec::Surface {
                name,
                texture,
                sampler,
            } => {
                let (_, view) = self.attachment(*texture)?;
                let Some(Asset::Sampler(sampler)) = self.assets.get(sampler) else {
                    anyhow::bail!("missing graphics sampler")
                };
                let image = crate::renderer::texture::GpuTexture {
                    view,
                    sampler: sampler.clone(),
                };
                self.surfaces
                    .insert(name.clone(), image.bind_group(device, material));
                return Ok(());
            }
            Spec::Pipeline(_) | Spec::ComputePipeline { .. } => {
                self.pipelines
                    .insert(id, Compiled::new(device, camera, lighting, r)?);
                return Ok(());
            }
            spec => {
                self.assets
                    .insert(id, checked(device, || Asset::new(device, spec))??);
                return Ok(());
            }
        };
        self.tasks.insert(
            id,
            Task {
                work,
                enabled: r.enabled,
                manual: update == Some(Update::Manual),
                rendered: None,
                revision: r.revision,
            },
        );
        Ok(())
    }
}

fn draw(pass: &mut wgpu::RenderPass<'_>, camera: &wgpu::BindGroup, draws: &[Batch]) -> u32 {
    pass.set_bind_group(0, camera, &[]);
    let mut previous: Option<&Batch> = None;
    for batch in draws {
        if previous.is_none_or(|last| last.pipeline != batch.pipeline) {
            pass.set_pipeline(&batch.pipeline);
        }
        if previous.is_none_or(|last| last.group != batch.group) {
            pass.set_bind_group(1, &batch.group, &[]);
        }
        for (slot, buffer) in batch.buffers.iter().enumerate() {
            if previous.and_then(|last| last.buffers.get(slot)) != Some(buffer) {
                pass.set_vertex_buffer(slot as u32, buffer.slice(..));
            }
        }
        if let Some((buffer, format, base)) = &batch.indices {
            if previous
                .and_then(|last| last.indices.as_ref())
                .is_none_or(|(last, kind, _)| last != buffer || kind != format)
            {
                pass.set_index_buffer(buffer.slice(..), *format);
            }
            pass.draw_indexed(batch.elements.clone(), *base, batch.instances.clone());
        } else {
            pass.draw(batch.elements.clone(), batch.instances.clone());
        }
        previous = Some(batch);
    }
    draws.len() as u32
}

#[derive(Default)]
pub(crate) struct Backend {
    pub source: Graphics,
    previous: Graphics,
    main: Option<Target>,
    owners: BTreeMap<String, Cache>,
    pending: Vec<(Arc<DispatchJob>, wgpu::Buffer)>,
}
impl Backend {
    #[cfg(not(target_arch = "wasm32"))]
    pub(in crate::renderer) fn exports(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: Option<&wgpu::Texture>,
    ) {
        for (name, owner) in self.source.0.iter() {
            if let Some(job) = &owner.export {
                job.result.get_or_init(|| {
                    let t = if let Some(id) = job.id {
                        let Some(Asset::Image(t, _)) =
                            self.owners.get(name).and_then(|c| c.assets.get(&id))
                        else {
                            return Err("target no longer available".into());
                        };
                        t
                    } else {
                        frame.ok_or_else(|| {
                            "frame capture requires a standalone player".to_owned()
                        })?
                    };
                    job.save(device, queue, t, name).map_err(|e| e.to_string())
                });
            }
        }
    }
    pub(in crate::renderer) fn has_surfaces(&self) -> bool {
        self.owners.values().any(|cache| !cache.surfaces.is_empty())
    }
    pub(in crate::renderer) fn surface(&self, name: &str) -> Option<&wgpu::BindGroup> {
        let (owner, _) = name.split_once(':')?;
        self.owners.get(owner)?.surfaces.get(name)
    }
    pub(in crate::renderer) fn sync(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layouts: [&wgpu::BindGroupLayout; 3],
        format: wgpu::TextureFormat,
        samples: u32,
        stats: &mut Uploads,
    ) {
        let main = Target {
            color: Some(format),
            depth: Some(wgpu::TextureFormat::Depth32Float),
            samples,
        };
        let changed = self.main != Some(main);
        if !changed && Arc::ptr_eq(&self.source.0, &self.previous.0) {
            return;
        }
        self.owners
            .retain(|name, _| self.source.0.contains_key(name));
        for (name, owner) in self.source.0.iter() {
            let cache = self.owners.entry(name.clone()).or_default();
            let prev = self.previous.0.get(name);
            if !changed && prev.is_some_and(|old| Arc::ptr_eq(old, owner)) {
                continue;
            }
            if let Some(old) = prev {
                for (id, source) in &old.rows {
                    if owner
                        .rows
                        .get(id)
                        .is_some_and(|r| Arc::ptr_eq(&r.spec, &source.spec))
                    {
                        continue;
                    }
                    if let Spec::Surface { name, .. } = &*source.spec {
                        cache.surfaces.remove(name);
                    }
                    cache.tasks.remove(id);
                    if !owner.rows.contains_key(id) {
                        cache.multisample.remove(id);
                    }
                    cache.pipelines.remove(id);
                    cache.assets.remove(id);
                }
            }
            // A retained pass may be updated to reference resources created after it.
            let is_pass =
                |r: &Resource| matches!(&*r.spec, Spec::RenderPass(_) | Spec::ComputePass(_));
            let resources = owner.rows.iter().filter(|(_, r)| !is_pass(r));
            let passes = owner.rows.iter().filter(|(_, r)| is_pass(r));
            for (&id, res) in resources.chain(passes) {
                let old = prev
                    .and_then(|o| o.rows.get(&id))
                    .filter(|r| Arc::ptr_eq(&r.spec, &res.spec));
                if old.is_none() || changed && matches!(&*res.spec,Spec::RenderPass(p) if p.main())
                {
                    cache.tasks.remove(&id);
                    if let Err(error) = cache.prepare(device, layouts, main, owner, id, res) {
                        tracing::error!(mod_id=name,resource=id,%error,"graphics resource disabled");
                        continue;
                    }
                }
                if let Some(task) = cache.tasks.get_mut(&id) {
                    task.enabled = res.enabled;
                    task.revision = res.revision;
                }
                if let Some(asset) = cache.assets.get(&id)
                    && old.is_none_or(|r| !Arc::ptr_eq(&r.data, &res.data))
                {
                    asset.upload(queue, old.map(|r| r.data.as_ref()), &res.data, stats);
                }
            }
        }
        self.previous = self.source.clone();
        self.main = Some(main);
    }

    pub(in crate::renderer) fn submitted(&mut self) {
        for (job, buffer) in self.pending.drain(..) {
            let staging = buffer.clone();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    let output = result.map_err(|e| e.to_string()).map(|()| {
                        let data = staging.slice(..).get_mapped_range().to_vec();
                        staging.unmap();
                        data
                    });
                    let _ = job.result.set(output);
                });
        }
    }

    pub(in crate::renderer) fn timings(&self, samples: &[crate::renderer::GpuTimes]) {
        for sample in samples {
            for span in &sample.spans {
                if !matches!(span.stage, GpuStage::Compute | GpuStage::Graphics) {
                    continue;
                }
                let Some((name, number)) = span.label.rsplit_once(" #") else {
                    continue;
                };
                let (Ok(id), Some(ms)) = (number.parse::<Id>(), span.ms) else {
                    continue;
                };
                if let Some(row) = self
                    .source
                    .0
                    .get(name)
                    .and_then(|owner| owner.rows.get(&id))
                {
                    let bits = (sample.frame << 32) | u64::from((ms * 1e6) as u32);
                    row.timing.store(bits, std::sync::atomic::Ordering::Relaxed);
                }
            }
        }
    }

    pub(in crate::renderer) fn encode(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: &wgpu::BindGroup,
        timer: Option<&Timestamps>,
    ) -> u32 {
        let mut count = 0;
        for (name, cache) in &mut self.owners {
            // A snapshot can be skipped, or displayed several times. Claim the shared
            // transaction exactly once and use a pass boundary between all dispatches.
            if let Some(job) = self.source.0.get(name).and_then(|owner| owner.job.as_ref())
                && job.submitted.set(()).is_ok()
            {
                let output = cache.assets.get(&job.buffer);
                if let Some(Asset::Buffer(buffer)) = output
                    && job.steps.iter().all(|step| {
                        matches!(
                            cache.tasks.get(&step.id).map(|t| &t.work),
                            Some(Work::Compute(..))
                        )
                    })
                {
                    for step in &job.steps {
                        if let Work::Compute(pipeline, group, _) = &cache.tasks[&step.id].work {
                            let mut pass =
                                encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                                    label: Some("graphics sequence"),
                                    timestamp_writes: timer.and_then(|t| {
                                        t.compute(
                                            GpuStage::Compute,
                                            &format!("{name} #{}", step.id),
                                        )
                                    }),
                                });
                            pass.set_pipeline(pipeline);
                            pass.set_bind_group(0, group, &[]);
                            let [x, y, z] = step.groups;
                            pass.dispatch_workgroups(x, y, z);
                        }
                    }
                    let staging = device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("graphics readback"),
                        size: u64::from(job.length),
                        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                        mapped_at_creation: false,
                    });
                    encoder.copy_buffer_to_buffer(
                        buffer,
                        u64::from(job.offset),
                        &staging,
                        0,
                        u64::from(job.length),
                    );
                    self.pending.push((job.clone(), staging));
                } else {
                    let _ = job.result.set(Err("compute resources unavailable".into()));
                }
            }
            for (id, task) in &mut cache.tasks {
                if !task.enabled || task.manual && task.rendered == Some(task.revision) {
                    continue;
                }
                match &task.work {
                    Work::Scene { .. } => continue,
                    Work::Offscreen {
                        color,
                        msaa,
                        depth,
                        draws,
                    } => {
                        let mut pass = gpu::Pass {
                            color: color.as_ref().map(|(v, c)| (v, wgpu::LoadOp::Clear(*c))),
                            depth: depth.as_ref().map(|(v, d)| (v, *d)),
                            msaa: msaa.as_ref(),
                            store_depth: msaa.is_none(),
                            timestamps: timer.and_then(|t| {
                                t.pass(GpuStage::Graphics, &format!("{name} #{id}"), metrics(draws))
                            }),
                            ..Default::default()
                        }
                        .begin(encoder, "graphics offscreen");
                        count += draw(&mut pass, camera, draws);
                    }
                    Work::Compute(pipeline, group, [x, y, z]) => {
                        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                            label: Some("graphics compute"),
                            timestamp_writes: timer.and_then(|t| {
                                t.compute(GpuStage::Compute, &format!("{name} #{id}"))
                            }),
                        });
                        pass.set_pipeline(pipeline);
                        pass.set_bind_group(0, group, &[]);
                        pass.dispatch_workgroups(*x, *y, *z);
                    }
                }
                task.rendered = Some(task.revision);
            }
        }
        count
    }
    pub(in crate::renderer) fn draw_scene(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        camera: &wgpu::BindGroup,
        secondary: bool,
        timer: Option<&Timestamps>,
    ) -> u32 {
        let mut count = 0;
        for (name, cache) in &self.owners {
            for (id, task) in &cache.tasks {
                if task.enabled
                    && let Work::Scene {
                        visibility,
                        draws,
                        feed_variant,
                    } = &task.work
                    && *visibility
                        != if secondary {
                            ViewVisibility::Main
                        } else {
                            ViewVisibility::Camera
                        }
                {
                    let draws = if secondary {
                        feed_variant.as_ref().unwrap_or(draws)
                    } else {
                        draws
                    };
                    let end = timer.and_then(|t| {
                        t.group(
                            pass,
                            GpuStage::Graphics,
                            &format!("{name} #{id}"),
                            metrics(draws),
                        )
                    });
                    count += draw(pass, camera, draws);
                    if let Some(t) = timer {
                        t.end_group(pass, end)
                    }
                }
            }
        }
        count
    }
}
