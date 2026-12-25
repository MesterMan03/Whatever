use super::spec::{Binding, Spec};
use crate::vfs::{Vfs, VfsPath};
use anyhow::{Context, Result, ensure};
use naga::{AddressSpace, ShaderStage, TypeInner};
#[cfg(not(target_arch = "wasm32"))]
use wgpu::naga;

pub(super) struct Program {
    pub code: String,
    pub minimum: Vec<u32>,
    pub threads: u32,
    pub fragment: bool,
    pub lighting: bool,
}
impl Program {
    pub fn load(
        owner: &str,
        manifest: Option<&crate::mods::ModManifest>,
        vfs: &dyn Vfs,
        spec: &Spec,
    ) -> Result<Option<Self>> {
        let (path, stage, entry, fragment) = match spec {
            Spec::Pipeline(p) => {
                p.validate()?;
                (
                    &p.shader,
                    ShaderStage::Vertex,
                    p.vertex.as_deref().unwrap_or("vs_main"),
                    p.fragment.as_deref().unwrap_or("fs_main"),
                )
            }
            Spec::ComputePipeline { shader, entry, .. } => (
                shader,
                ShaderStage::Compute,
                entry.as_deref().unwrap_or("cs_main"),
                "",
            ),
            _ => return Ok(None),
        };
        let path = VfsPath::parse(path).context("expected mod://path.wgsl")?;
        ensure!(
            (path.mod_id == owner
                || manifest.is_some_and(
                    |m| m.meta.id == owner && m.dependencies.contains_key(&path.mod_id)
                ))
                && path.path.ends_with(".wgsl"),
            "graphics shaders must belong to the calling mod or a direct dependency"
        );
        let source = super::includes::Source::read(vfs, &path)?;
        let original = &source.text;
        let code = crate::renderer::expand_shader(original).into_owned();
        let module = naga::front::wgsl::parse_str(&code).map_err(|e| {
            source.diagnostic(
                e.location(&code).map(|p| (p.line_number, p.line_position)),
                e.emit_to_string(&code),
            )
        })?;
        let info = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .map_err(|e| {
            source.diagnostic(
                e.location(&code).map(|p| (p.line_number, p.line_position)),
                e.emit_to_string(&code),
            )
        })?;
        let mut sizes = naga::proc::Layouter::default();
        sizes.update(module.to_ctx())?;
        let bindings = spec.bindings();
        ensure!(
            bindings.len() <= 16
                && bindings
                    .iter()
                    .filter(|b| matches!(b, Binding::Storage | Binding::WriteStorage))
                    .count()
                    <= 8
                && bindings
                    .iter()
                    .filter(|b| matches!(b, Binding::Uniform))
                    .count()
                    <= 11,
            "too many graphics bindings"
        );
        let mut minimum = vec![0; bindings.len()];
        let mut threads = 1;
        let mut found = false;
        let mut lighting = false;
        let mut has_fragment = false;
        for (i, ep) in module.entry_points.iter().enumerate() {
            if ep.stage == stage && ep.name == entry {
                found = true;
                if stage == ShaderStage::Compute {
                    let [x, y, z] = ep.workgroup_size;
                    ensure!(
                        x > 0
                            && y > 0
                            && z > 0
                            && x <= 256
                            && y <= 256
                            && z <= 64
                            && x * y * z <= 256,
                        "invalid compute workgroup"
                    );
                    threads = x * y * z;
                }
            } else if stage == ShaderStage::Vertex
                && ep.stage == ShaderStage::Fragment
                && ep.name == fragment
            {
                has_fragment = true;
            } else {
                continue;
            }
            for (h, var) in module.global_variables.iter() {
                let Some(slot) = &var.binding else { continue };
                if info.get_entry_point(i)[h].is_empty() {
                    continue;
                }
                let size = sizes[var.ty].size;
                if stage == ShaderStage::Vertex && slot.group == 0 {
                    ensure!(
                        slot.binding == 0 && var.space == AddressSpace::Uniform && size <= 112,
                        "group 0 is reserved for the camera"
                    );
                    continue;
                }
                if stage == ShaderStage::Vertex && slot.group == 2 {
                    // Only the engine's appended WGSL is allowed to declare
                    // clustered resources. Keep other mod bindings private.
                    let shared = ep.stage == ShaderStage::Fragment
                        && (1..=6).contains(&slot.binding)
                        && module
                            .global_variables
                            .get_span(h)
                            .to_range()
                            .is_some_and(|range| range.start >= original.len());
                    ensure!(
                        shared
                            || (slot.binding == 0
                                && var.space == AddressSpace::Uniform
                                && size <= 416),
                        "group 2 is reserved for the scene lighting uniform and clustered helpers"
                    );
                    lighting = true;
                    continue;
                }
                let n = slot.binding as usize;
                ensure!(
                    slot.group == u32::from(stage != ShaderStage::Compute) && n < bindings.len(),
                    "missing shader binding {}",
                    slot.binding
                );
                let kind = match var.space {
                    AddressSpace::Uniform => Binding::Uniform,
                    AddressSpace::Storage { access } => {
                        if access.contains(naga::StorageAccess::STORE) {
                            Binding::WriteStorage
                        } else {
                            Binding::Storage
                        }
                    }
                    AddressSpace::Handle => match module.types[var.ty].inner {
                        TypeInner::Sampler { comparison: false } => Binding::Sampler,
                        TypeInner::Sampler { comparison: true } => Binding::ComparisonSampler,
                        TypeInner::Image {
                            dim: naga::ImageDimension::D2,
                            arrayed: false,
                            class: naga::ImageClass::Depth { multi: false },
                        } => Binding::Depth,
                        TypeInner::Image {
                            dim: naga::ImageDimension::D2,
                            arrayed,
                            class:
                                naga::ImageClass::Sampled {
                                    kind: naga::ScalarKind::Float,
                                    multi: false,
                                },
                        } => {
                            if arrayed {
                                Binding::TextureArray
                            } else {
                                Binding::Texture
                            }
                        }
                        _ => anyhow::bail!("unsupported graphics image or sampler"),
                    },
                    _ => anyhow::bail!("unsupported graphics binding"),
                };
                ensure!(bindings[n] == kind, "wrong shader binding type at {n}");
                minimum[n] = minimum[n].max(size);
            }
        }
        ensure!(found, "missing shader entry {entry}");
        Ok(Some(Self {
            code,
            minimum,
            threads,
            fragment: has_fragment,
            lighting,
        }))
    }
}
