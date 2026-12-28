use super::{memory::Memory, program::Program, spec::*};
use crate::vfs::Vfs;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

pub(super) struct DispatchJob {
    pub steps: Vec<Dispatch>,
    pub buffer: Id,
    pub offset: u32,
    pub length: u32,
    pub submitted: OnceLock<()>,
    pub result: OnceLock<Result<Vec<u8>, String>>,
}

#[derive(Clone, Default)]
pub(crate) struct Graphics(pub(super) Arc<BTreeMap<String, Arc<Owner>>>);

#[derive(Clone, Default)]
pub(super) struct Owner {
    pub rows: BTreeMap<Id, Resource>,
    #[cfg(not(target_arch = "wasm32"))]
    pub export: Option<Arc<super::readback::Export>>,
    pub job: Option<Arc<DispatchJob>>,
    next: Id,
    bytes: usize,
}

#[derive(Clone)]
pub(super) struct Resource {
    pub spec: Arc<Spec>,
    pub program: Option<Arc<Program>>,
    pub data: Arc<Memory>,
    pub enabled: bool,
    pub revision: u64,
    pub timing: Arc<AtomicU64>,
    cost: usize,
    gpu_written: bool,
}

// Trusted native scripts may stage high-resolution color, depth and MSAA
// targets simultaneously. This is an accounting ceiling, not a reservation.
// The VM is selected by the host, never by the graphics request.
fn byte_limit(trusted_native: bool) -> usize {
    if trusted_native { 768 << 20 } else { 128 << 20 }
}

impl Graphics {
    pub(crate) fn pass_time(&self, owner: &str, request: &Value) -> Result<Value> {
        let id: Id = serde_json::from_value(request["id"].clone())?;
        let row = self
            .0
            .get(owner)
            .and_then(|o| o.rows.get(&id))
            .context("unknown graphics resource")?;
        let bits = row.timing.load(Ordering::Relaxed);
        if bits == 0 {
            return Ok(Value::Null);
        }
        Ok(json!({"frame":bits>>32, "ms": f64::from(bits as u32)/1e6}))
    }

    pub(crate) fn poll_compute(&mut self, owner: &str) -> Result<Vec<u8>> {
        let Some(job) = self.0.get(owner).and_then(|o| o.job.as_ref()) else {
            anyhow::bail!("no pending compute readback");
        };
        if job.result.get().is_none() {
            return Ok(Vec::new());
        }
        let rows = Arc::make_mut(
            Arc::make_mut(&mut self.0)
                .get_mut(owner)
                .context("unknown graphics owner")?,
        );
        let job = rows.job.take().context("missing compute job")?;
        rows.bytes -= job.length as usize;
        job.result
            .get()
            .context("incomplete compute result")?
            .clone()
            .map_err(anyhow::Error::msg)
    }

    pub(crate) fn memory_usage(&self, owner: &str, trusted_native: bool) -> Value {
        let rows = self.0.get(owner);
        json!({
            "bytes": rows.map_or(0, |r|r.bytes),
            "resources": rows.map_or(0, |r|r.rows.len()),
            "limit": byte_limit(trusted_native),
        })
    }

    pub(crate) fn same_snapshot(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn static_inputs(&self) -> bool {
        self.0.values().all(|owner| {
            owner.job.is_none()
                && owner.rows.values().all(|resource| {
                    !resource.enabled
                        || match resource.spec.as_ref() {
                            Spec::ComputePass(_) => false,
                            Spec::RenderPass(pass) => {
                                pass.main() || pass.update == Some(Update::Manual)
                            }
                            _ => true,
                        }
                })
        })
    }

    #[cfg(test)]
    pub fn test_bytes(&self, owner: &str, id: Id) -> Option<&[u8]> {
        Some(
            self.0
                .get(owner)?
                .rows
                .get(&id)?
                .data
                .base
                .as_ref()?
                .as_slice(),
        )
    }
    pub fn remove(&mut self, owner: &str) {
        Arc::make_mut(&mut self.0).remove(owner);
    }
    #[cfg(test)]
    pub fn command(&mut self, owner: &str, vfs: &dyn Vfs, request: Value) -> Result<Value> {
        self.command_with_manifest(owner, None, vfs, request, false)
    }
    pub fn command_with_manifest(
        &mut self,
        owner: &str,
        manifest: Option<&crate::mods::ModManifest>,
        vfs: &dyn Vfs,
        request: Value,
        trusted_native: bool,
    ) -> Result<Value> {
        let action: Action = serde_json::from_value(request)?;
        let owners = Arc::make_mut(&mut self.0);
        let rows = Arc::make_mut(owners.entry(owner.into()).or_default());
        match action {
            Action::Dispatch {
                steps,
                buffer,
                offset,
                length,
            } => {
                ensure!(rows.job.is_none(), "compute readback still pending");
                ensure!(steps.len() <= 64, "too many compute dispatches");
                let Spec::Buffer { size } = rows.spec(buffer)? else {
                    anyhow::bail!("expected readback buffer")
                };
                ensure!(
                    length > 0
                        && length % 4 == 0
                        && offset % 4 == 0
                        && offset.checked_add(length).is_some_and(|end| end <= *size),
                    "invalid readback range"
                );
                ensure!(
                    length <= if trusted_native { 8 << 20 } else { 64 << 10 },
                    "readback size limit exceeded"
                );
                ensure!(
                    (length as usize) <= byte_limit(trusted_native).saturating_sub(rows.bytes),
                    "graphics allocation limit reached"
                );
                for step in &steps {
                    let Spec::ComputePass(pass) = rows.spec(step.id)? else {
                        anyhow::bail!("expected compute pass")
                    };
                    ensure!(
                        !rows.rows[&step.id].enabled,
                        "explicit dispatch requires a disabled compute pass"
                    );
                    rows.check_compute(&ComputePass {
                        groups: step.groups,
                        ..pass.clone()
                    })?;
                }
                rows.bytes += length as usize;
                rows.job = Some(Arc::new(DispatchJob {
                    steps,
                    buffer,
                    offset,
                    length,
                    submitted: OnceLock::new(),
                    result: OnceLock::new(),
                }));
                return Ok(json!(trusted_native));
            }
            Action::Create { descriptor } => {
                ensure!(
                    trusted_native || rows.rows.len() < 512,
                    "graphics resource limit reached"
                );
                let id = rows
                    .next
                    .checked_add(1)
                    .context("graphics handle limit reached")?;
                if let Spec::Surface {
                    name,
                    texture,
                    sampler,
                } = &descriptor
                {
                    rows.check_surface(owner, name, *texture, *sampler)?;
                }
                let program = Program::load(owner, manifest, vfs, &descriptor)?.map(Arc::new);
                let mut cost = descriptor.size()? + program.as_ref().map_or(0, |p| p.code.len());
                if let Spec::RenderPass(p) = &descriptor
                    && p.samples != 1
                {
                    ensure!(
                        p.samples == 4 && p.depth.is_none(),
                        "4x MSAA uses private depth"
                    );
                    let color = p.color.context("MSAA requires a color target")?;
                    let [w, h] = rows.target(color, false)?;
                    let Spec::Target(image) = rows.spec(color)? else {
                        anyhow::bail!("missing resolve target");
                    };
                    cost += (w * h * (image.bpp() + 4) * p.samples) as usize;
                }
                let limit = byte_limit(trusted_native);
                ensure!(
                    cost <= limit.saturating_sub(rows.bytes),
                    "graphics allocation limit reached for {owner}: {} bytes in use, {cost} requested, {limit} allowed",
                    rows.bytes
                );
                let enabled = match &descriptor {
                    Spec::RenderPass(p) => p.enabled,
                    Spec::ComputePass(p) => p.enabled,
                    _ => true,
                };
                rows.validate(id, &descriptor, trusted_native)?;
                if let Spec::ComputePass(p) = &descriptor {
                    let pipeline = rows.rows[&p.pipeline].spec.clone();
                    for (&i, &kind) in p.bindings.iter().zip(pipeline.bindings()) {
                        if kind == Binding::WriteStorage {
                            rows.rows
                                .get_mut(&i)
                                .context("missing compute output")?
                                .gpu_written = true;
                        }
                    }
                }
                rows.rows.insert(
                    id,
                    Resource {
                        spec: Arc::new(descriptor),
                        program,
                        data: Arc::default(),
                        enabled,
                        revision: 0,
                        timing: Arc::default(),
                        cost,
                        gpu_written: false,
                    },
                );
                rows.bytes += cost;
                rows.next = id;
                return Ok(json!(id));
            }
            Action::LoadAsset { id, path } => {
                let resource = rows.spec(id)?;
                ensure!(
                    matches!(resource, Spec::Buffer { .. } | Spec::Texture(_)),
                    "expected buffer or texture"
                );
                let size = resource.size()?;
                let uri = crate::vfs::VfsPath::parse(&path).context("expected mod://path")?;
                ensure!(
                    uri.mod_id == owner,
                    "graphics assets must belong to the calling mod"
                );
                let bytes = if uri.path.to_ascii_lowercase().ends_with(".wmat") {
                    let Spec::Texture(image) = resource else {
                        anyhow::bail!("materials require a texture")
                    };
                    image.load_material(vfs, owner, &path)?
                } else {
                    ensure!(
                        uri.path.ends_with(".bin"),
                        "expected a .bin file or texture .wmat"
                    );
                    vfs.read(&uri)?
                };
                ensure!(bytes.len() == size, "graphics asset size mismatch");
                self.upload(owner, json!({"id":id}), bytes)?;
            }
            Action::Destroy { id } => {
                ensure!(
                    !rows
                        .job
                        .as_ref()
                        .is_some_and(|j| j.buffer == id || j.steps.iter().any(|s| s.id == id)),
                    "compute readback still pending"
                );
                ensure!(
                    !rows.rows.values().any(|r| r.spec.references(id)),
                    "destroy dependent passes or surfaces first"
                );
                let old = rows.rows.remove(&id).context("unknown graphics resource")?;
                rows.bytes -= old.cost;
            }
            Action::Draws { id, draws } => {
                let Spec::RenderPass(original) = rows.spec(id)? else {
                    anyhow::bail!("expected render pass")
                };
                let spec = Spec::RenderPass(RenderPass {
                    draws,
                    color: original.color,
                    depth: original.depth,
                    visibility: original.visibility,
                    samples: original.samples,
                    clear_color: original.clear_color,
                    clear_depth: original.clear_depth,
                    update: original.update,
                    enabled: original.enabled,
                });
                rows.validate(id, &spec, trusted_native)?;
                rows.pass(id)?.spec = Arc::new(spec);
            }
            Action::Enable { id, enabled } => {
                ensure!(
                    !rows
                        .job
                        .as_ref()
                        .is_some_and(|j| j.steps.iter().any(|s| s.id == id)),
                    "compute readback still pending"
                );
                rows.pass(id)?.enabled = enabled;
            }
            Action::Invalidate { id } => rows.pass(id)?.revision += 1,
        }
        Ok(Value::Null)
    }
    pub fn upload(&mut self, owner: &str, request: Value, bytes: Vec<u8>) -> Result<()> {
        let u: Upload = serde_json::from_value(request)?;
        let rows = Arc::make_mut(
            Arc::make_mut(&mut self.0)
                .get_mut(owner)
                .context("no graphics resources")?,
        );
        let spec = rows.spec(u.id)?;
        let region = u.range(spec, bytes.len())?;
        let size = spec.size()?;
        let is_buffer = matches!(spec, Spec::Buffer { .. });
        let (pitch, unit) = match spec {
            Spec::Texture(i) => ((i.width * i.bpp()) as usize, i.bpp() as usize),
            _ => (size, 1),
        };
        // No CPU shadow contains live compute output. A partial replacement could
        // otherwise resurrect stale bytes when the bounded edit log compacts.
        let gpu_written = rows.rows[&u.id].gpu_written;
        ensure!(
            !gpu_written || bytes.len() == size,
            "compute output requires a full CPU replacement"
        );
        let remains_gpu_written = gpu_written && rows.writable(u.id);
        let row = rows
            .rows
            .get_mut(&u.id)
            .context("missing graphics resource")?;
        row.gpu_written = remains_gpu_written;
        Arc::make_mut(&mut row.data).write(region, bytes, size, pitch, unit, is_buffer);
        Ok(())
    }
}
impl Owner {
    fn spec(&self, id: Id) -> Result<&Spec> {
        Ok(&self
            .rows
            .get(&id)
            .context("unknown graphics resource")?
            .spec)
    }
    fn pass(&mut self, id: Id) -> Result<&mut Resource> {
        let entry = self.rows.get_mut(&id).context("unknown graphics pass")?;
        ensure!(
            matches!(&*entry.spec, Spec::RenderPass(_) | Spec::ComputePass(_)),
            "expected graphics pass"
        );
        Ok(entry)
    }
    fn writable(&self, id: Id) -> bool {
        self.rows.values().any(|r| {
            let Spec::ComputePass(pass) = &*r.spec else {
                return false;
            };
            pass.bindings
                .iter()
                .zip(self.rows[&pass.pipeline].spec.bindings())
                .any(|(&i, &t)| i == id && t == Binding::WriteStorage)
        })
    }
    fn check_bindings(&self, pipeline: Id, ids: &[Id]) -> Result<&Program> {
        let resource = self.rows.get(&pipeline).context("missing pipeline")?;
        let program = resource.program.as_deref().context("expected pipeline")?;
        let kinds = resource.spec.bindings();
        ensure!(
            ids.len() == kinds.len(),
            "wrong number of graphics bindings"
        );
        for (n, (&id, &kind)) in ids.iter().zip(kinds).enumerate() {
            let valid = match (self.spec(id)?, kind) {
                (
                    Spec::Buffer { size },
                    Binding::Storage | Binding::WriteStorage | Binding::Uniform,
                ) => {
                    if kind == Binding::WriteStorage {
                        ensure!(
                            ids.iter().filter(|&&other| other == id).count() == 1,
                            "aliased compute output"
                        )
                    }
                    *size >= program.minimum[n] && (kind != Binding::Uniform || *size <= 65536)
                }
                (Spec::Texture(image) | Spec::Target(image), Binding::Texture) => {
                    image.format != Format::Depth32Float && image.layers == 1
                }
                (Spec::Texture(image), Binding::TextureArray) => image.layers > 1,
                (Spec::Target(image), Binding::Depth) => image.format == Format::Depth32Float,
                (Spec::Sampler { compare: None, .. }, Binding::Sampler)
                | (
                    Spec::Sampler {
                        compare: Some(_), ..
                    },
                    Binding::ComparisonSampler,
                ) => true,
                _ => false,
            };
            ensure!(valid, "wrong resource or buffer size at binding {n}");
        }
        Ok(program)
    }
    fn target(&self, id: Id, depth: bool) -> Result<[u32; 2]> {
        let Spec::Target(image) = self.spec(id)? else {
            anyhow::bail!("expected render target")
        };
        ensure!(
            depth == (image.format == Format::Depth32Float),
            "wrong attachment format"
        );
        Ok([image.width, image.height])
    }
    fn validate(&self, id: Id, spec: &Spec, trusted_native: bool) -> Result<()> {
        match spec {
            Spec::ComputePass(p) => self.check_compute(p)?,
            Spec::RenderPass(p) => {
                self.check_attachments(id, p)?;
                // Trusted native games stream variable-size batches. Keep the
                // sandbox work quotas for Wasm and validate every buffer range.
                ensure!(trusted_native || p.draws.len() <= 256, "too many draws");
                let mut vertices = 0u64;
                let mut previous: Option<(&Draw, &Pipeline)> = None;
                for draw in &p.draws {
                    // Binding and attachment checks depend only on the pass,
                    // pipeline and binding IDs, all immutable during validation.
                    let pipe = match previous {
                        Some((last, pipe))
                            if last.pipeline == draw.pipeline && last.bindings == draw.bindings =>
                        {
                            pipe
                        }
                        _ => self.check_draw(id, p, draw)?,
                    };
                    previous = Some((draw, pipe));
                    let count = self.check_ranges(pipe, draw)?;
                    if !trusted_native {
                        ensure!(count <= 16 << 20, "draw exceeds vertex budget");
                        vertices += count;
                        ensure!(vertices <= 32 << 20, "pass exceeds vertex budget");
                    }
                }
            }
            _ => return Ok(()),
        }
        let other_passes = self.rows.iter().filter(|(k, r)| {
            **k != id && matches!(&*r.spec, Spec::ComputePass(_) | Spec::RenderPass(_))
        });
        ensure!(other_passes.count() < 64, "pass limit exceeded");
        Ok(())
    }

    fn check_surface(&self, owner: &str, name: &str, texture: Id, sampler: Id) -> Result<()> {
        ensure!(
            name.len() <= 128
                && name
                    .split_once(':')
                    .is_some_and(|(prefix, local)| prefix == owner && !local.is_empty()),
            "surface name must be mod_id:name"
        );
        ensure!(
            !self
                .rows
                .values()
                .any(|r| matches!(&*r.spec,Spec::Surface{name:other,..} if other==name)),
            "duplicate surface name"
        );
        ensure!(
            matches!(self.spec(texture)?,Spec::Texture(image)|Spec::Target(image) if image.format!=Format::Depth32Float && image.layers==1),
            "surface requires a color image"
        );
        ensure!(
            matches!(self.spec(sampler)?, Spec::Sampler { compare: None, .. }),
            "surface requires a sampler"
        );
        Ok(())
    }

    fn check_compute(&self, p: &ComputePass) -> Result<()> {
        ensure!(
            matches!(self.spec(p.pipeline)?, Spec::ComputePipeline { .. }),
            "expected compute pipeline"
        );
        let program = self.check_bindings(p.pipeline, &p.bindings)?;
        ensure!(
            p.groups.iter().all(|n| (1..=65535).contains(n)),
            "invalid compute group count"
        );
        let groups = p.groups.iter().map(|n| u64::from(*n)).product::<u64>();
        ensure!(
            groups * u64::from(program.threads) <= 16 << 20,
            "compute work limit exceeded"
        );
        Ok(())
    }

    fn check_attachments(&self, id: Id, p: &RenderPass) -> Result<()> {
        ensure!(
            p.main() || p.visibility.is_none(),
            "visibility is for scene passes only"
        );
        if p.main() {
            ensure!(
                p.update != Some(Update::Manual)
                    && p.clear_color.is_none()
                    && p.clear_depth.is_none(),
                "main passes share scene clears and draw every frame"
            );
        }
        ensure!(
            p.clear_depth
                .is_none_or(|d| (p.depth.is_some() || p.samples == 4) && (0.0..=1.0).contains(&d)),
            "invalid clear depth"
        );
        ensure!(
            p.clear_color
                .is_none_or(|v| p.color.is_some() && v.iter().all(|c| c.is_finite())),
            "invalid clear color"
        );
        let color = p.color.map(|c| self.target(c, false)).transpose()?;
        let depth = p.depth.map(|d| self.target(d, true)).transpose()?;
        ensure!(
            color.is_none() || depth.is_none() || color == depth,
            "mismatched render target sizes"
        );
        for target in [p.color, p.depth].into_iter().flatten() {
            let history = matches!(self.spec(target)?,Spec::Target(image) if image.history);
            for (&other, r) in &self.rows {
                if id == other || matches!(&*r.spec, Spec::Surface { .. }) {
                    continue;
                }
                if let Spec::RenderPass(q) = r.spec.as_ref() {
                    ensure!(
                        q.depth != Some(target) && q.color != Some(target),
                        "render target already has a writer"
                    );
                    if q.main() {
                        continue;
                    }
                }
                ensure!(
                    history || other > id || !r.spec.references(target),
                    "create the producer before its consumer"
                );
            }
        }
        Ok(())
    }

    fn check_draw(&self, id: Id, p: &RenderPass, draw: &Draw) -> Result<&Pipeline> {
        let Spec::Pipeline(pipe) = self.spec(draw.pipeline)? else {
            anyhow::bail!("expected render pipeline")
        };
        let program = self.check_bindings(draw.pipeline, &draw.bindings)?;
        ensure!(
            p.main() || !program.lighting,
            "scene lighting requires a main pass"
        );
        ensure!(
            !p.main() && p.color.is_none() || program.fragment,
            "missing fragment entry point"
        );
        for &input in &draw.bindings {
            ensure!(
                Some(input) != p.color && Some(input) != p.depth,
                "render pass cannot sample its own attachment"
            );
            if !p.main() && matches!(self.spec(input)?, Spec::Target(image) if !image.history) {
                let later = self
                    .rows
                    .range((std::ops::Bound::Excluded(id), std::ops::Bound::Unbounded));
                let late_writer = later.into_iter().any(|(_, r)| {
                    matches!(r.spec.as_ref(),
                       Spec::RenderPass(q) if q.depth==Some(input)||q.color==Some(input)
                    )
                });
                ensure!(!late_writer, "create the producer before its consumer");
            }
        }
        Ok(pipe)
    }

    fn check_ranges(&self, pipe: &Pipeline, draw: &Draw) -> Result<u64> {
        let (count, end_v) = match (draw.vertex_count, &draw.indices) {
            (Some(count), None) => (
                count,
                draw.first_vertex
                    .checked_add(count)
                    .context("vertex range overflow")?,
            ),
            (None, Some(indices)) if draw.first_vertex == 0 => {
                let Spec::Buffer { size } = self.spec(indices.buffer)? else {
                    anyhow::bail!("expected index buffer")
                };
                let end = indices
                    .first
                    .checked_add(indices.count)
                    .context("index range overflow")?;
                ensure!(
                    end <= size / indices.format().byte_size() as u32,
                    "draw reads past index buffer end"
                );
                // Indexed fetches can be produced entirely on the GPU. WebGPU bounds
                // checks those fetches against each bound vertex buffer.
                (indices.count, 1)
            }
            _ => anyhow::bail!("supply either vertexCount or indices"),
        };
        ensure!(count > 0 && draw.instance_count > 0, "empty draw");
        let end_i = draw
            .first_instance
            .checked_add(draw.instance_count)
            .context("instance range overflow")?;
        ensure!(
            draw.buffers.len() == pipe.buffers.len(),
            "wrong vertex buffer count"
        );
        for (&buffer, layout) in draw.buffers.iter().zip(&pipe.buffers) {
            let Spec::Buffer { size } = self.spec(buffer)? else {
                anyhow::bail!("expected vertex buffer")
            };
            let end = if layout.step_mode == Some(Step::Instance) {
                end_i
            } else {
                end_v
            };
            ensure!(end <= size / layout.stride, "draw reads past buffer end");
        }
        let vertices = u64::from(count) * u64::from(draw.instance_count);
        Ok(vertices)
    }
}
