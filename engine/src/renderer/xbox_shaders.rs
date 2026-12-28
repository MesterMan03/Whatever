//! Offline FXC for the UWP player. Rebuild the engine's fixed bind groups
//! without a D3D device. The player independently translates validated WGSL
//! and checks the full HLSL key before using any packaged bytecode.
use super::{
    camera_pass, fxc_archive as archive, instancing::Mode, reconstruction, render::MaterialSource,
};
use anyhow::{Context, Result, ensure};
use std::{fs, path::Path};
use wgpu::naga::{
    self, ShaderStage,
    back::{hlsl, pipeline_constants},
    valid::{Capabilities, ValidationFlags, Validator},
};
use windows::Win32::Graphics::Direct3D::Fxc;

#[derive(Clone, Copy, PartialEq)]
enum Binding {
    Uniform,
    Resource,
    Sampler,
    Absent,
}
use Binding::*;

// The DX12 backend numbers CBV and SRV registers across groups. Each
// group with samplers also consumes one SRV for its sampler indices.
fn layout(groups: &[&[Binding]]) -> hlsl::Options {
    let mut options = hlsl::Options {
        fake_missing_bindings: false,
        ..Default::default()
    };
    // wgpu-hal aliases the two 2048-entry heaps in space 0. Naga's
    // standalone default puts comparison samplers in space 1 instead.
    options.sampler_heap_target.comparison_samplers = hlsl::BindTarget {
        register: 2048,
        ..Default::default()
    };
    let (mut cb, mut srv) = (0, 0);
    for (group, entries) in groups.iter().enumerate() {
        let group = group as u32;
        let mut sampler = 0;
        for (binding, ty) in entries.iter().enumerate() {
            let register = match ty {
                Uniform => &mut cb,
                Resource => &mut srv,
                Sampler => &mut sampler,
                Absent => continue,
            };
            let target = hlsl::BindTarget {
                space: if *ty == Sampler { 255 } else { 0 },
                register: *register,
                ..Default::default()
            };
            options.binding_map.insert(
                naga::ResourceBinding {
                    group,
                    binding: binding as u32,
                },
                target,
            );
            *register += 1;
        }
        if sampler != 0 {
            options.sampler_buffer_binding_map.insert(
                hlsl::SamplerIndexBufferKey { group },
                hlsl::BindTarget {
                    register: srv,
                    ..Default::default()
                },
            );
            srv += 1;
        }
    }
    options.special_constants_binding = Some(hlsl::BindTarget {
        register: cb,
        ..Default::default()
    });
    options
}

const FLAGS: u32 = Fxc::D3DCOMPILE_ENABLE_STRICTNESS;
fn bake(
    items: &mut archive::Shaders,
    wgsl: &str,
    groups: &[&[Binding]],
    vertex: &str,
    fragment: Option<&str>,
) -> Result<()> {
    let module = naga::front::wgsl::parse_str(wgsl)?;
    let info = Validator::new(ValidationFlags::all(), Capabilities::empty()).validate(&module)?;
    let (module, info) =
        pipeline_constants::process_overrides(&module, &info, &Default::default())?;
    let options = layout(groups);
    let mut emit = |stage, name: &str, next: Option<&str>, profile| -> Result<()> {
        // Link the VS outputs to the actual PS, including the depth-only pass.
        let fragment = next
            .map(|entry| {
                hlsl::FragmentEntryPoint::new(&module, entry).context("missing fragment stage")
            })
            .transpose()?;
        let mut source = String::new();
        let reflection =
            hlsl::Writer::new(&mut source, &options).write(&module, &info, fragment.as_ref())?;
        let idx = module
            .entry_points
            .iter()
            .position(|ep| ep.stage == stage && ep.name == name)
            .with_context(|| format!("missing shader entry {name}"))?;
        let raw = reflection.entry_point_names[idx]
            .as_ref()
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let key = archive::key(&source, raw, profile, FLAGS);
        if let std::collections::btree_map::Entry::Vacant(slot) = items.entry(key) {
            slot.insert(super::fxc::compile(&source, raw, profile, FLAGS)?);
        }
        Ok(())
    };
    emit(ShaderStage::Vertex, vertex, fragment, "vs_5_1")?;
    if let Some(ps) = fragment {
        emit(ShaderStage::Fragment, ps, None, "ps_5_1")?;
    }
    Ok(())
}

// Scripted Graphics pipelines may use several layouts and entry points per
// module. The exporter cannot infer unused bindings from WGSL reflection.
// Each hint names the VS, PS and group 1 layout (U = CBV, R = SRV, S = sampler).
const PIPELINE: &str = "// whatever:xbox-pipeline ";
fn graphics_pipelines(items: &mut archive::Shaders, source: &str, hints: &str) -> Result<()> {
    let code = super::expand_shader(source);
    for (index, hint) in hints
        .lines()
        .filter_map(|line| line.trim().strip_prefix(PIPELINE))
        .enumerate()
    {
        ensure!(index < 32, "too many Xbox pipeline hints");
        let fields = hint.split_whitespace().collect::<Vec<_>>();
        let [vs, ps, bindings] = fields.as_slice() else {
            anyhow::bail!("expected Xbox vertex, fragment and bindings");
        };
        ensure!(bindings.len() <= 16, "too many Xbox bindings");
        let mut group = Vec::new();
        for binding in bindings.bytes() {
            group.push(match binding {
                b'U' => Uniform,
                b'R' => Resource,
                b'S' => Sampler,
                _ => anyhow::bail!("invalid Xbox binding in {hint}"),
            });
        }
        bake(items, &code, &[&[Uniform], &group], vs, Some(ps))
            .with_context(|| format!("precompiling {hint}"))?;
    }
    Ok(())
}

fn asset(items: &mut archive::Shaders, original: &str) -> Result<()> {
    if original.contains("camera_main") && !original.contains("@vertex") {
        return bake(
            items,
            &camera_pass::source(original)?,
            &[&[Resource, Sampler, Uniform]],
            "weCameraVertex",
            Some("weCameraFragment"),
        );
    }
    material(
        items,
        original,
        Mode::from_source(original.as_bytes()) != Mode::Cpu,
    )
}

fn material(items: &mut archive::Shaders, original: &str, instanced: bool) -> Result<()> {
    let vertex = if instanced { "vs_instanced" } else { "vs_main" };
    let src = MaterialSource::new(original, instanced);
    let material: &[Binding] = if super::materials::uses_array(original.as_bytes()) {
        &[Resource, Sampler, Resource, Uniform]
    } else {
        &[Resource, Sampler]
    };
    let mut groups: Vec<&[Binding]> = vec![
        &[Uniform],
        material,
        &[
            Uniform, Resource, Resource, Resource, Resource, Sampler, Uniform,
        ],
    ];
    if src.kind == super::planar::Kind::Glass {
        groups.push(&[Resource, Sampler, Uniform]);
    }
    bake(items, &src.code, &groups, vertex, Some("fs_main"))?;
    if src.kind == super::planar::Kind::Custom {
        bake(items, &src.code, &groups, vertex, Some("fs_reflection"))?;
    }
    if src.prepass {
        bake(items, &src.code, &groups, vertex, Some("weDepthOnly"))?;
    }
    Ok(())
}

fn builtins(items: &mut archive::Shaders) -> Result<()> {
    for instanced in [false, true] {
        material(items, super::render::BASIC_REFLECTION, instanced)?;
    }
    for vertex in ["world_position", "local_position"] {
        bake(
            items,
            include_str!("shadow_depth.wgsl"),
            &[&[Uniform]],
            vertex,
            None,
        )?;
    }
    // The automatic layout contains only resources used by each entry.
    for multisampled in [false, true] {
        let mist = super::volumetrics::source(multisampled);
        bake(
            items,
            &mist,
            &[&[Uniform, Resource, Resource, Sampler]],
            "triangle",
            Some("integrate"),
        )?;
        bake(
            items,
            &mist,
            &[&[Uniform, Resource, Absent, Absent, Resource]],
            "triangle",
            Some("composite"),
        )?;
        let wgsl = reconstruction::source(multisampled);
        let mut pass =
            |name, bindings: &[Binding]| bake(items, &wgsl, &[bindings], "triangle", Some(name));
        if !multisampled {
            pass("reconstruct", &[Resource, Sampler])?;
        }
        pass("analyse", &[Resource, Sampler, Uniform, Resource, Resource])?;
        pass(
            "estimate",
            &[Absent, Sampler, Uniform, Absent, Absent, Resource],
        )?;
        pass(
            "interpolate",
            &[
                Resource, Sampler, Uniform, Resource, Absent, Resource, Resource,
            ],
        )?;
    }
    Ok(())
}

/// Read only the finished, unencrypted game packs. Never execute scripts or
/// start the game to discover shaders. Optional misses use the standard FXC path.
pub fn precompile_xbox_shaders(
    game: &Path,
    ui_shader: Option<&str>,
    progress: &mut impl FnMut(String),
) -> Result<usize> {
    let catalog = crate::packing::Catalog::open(game, None, false)?;
    let mut items = archive::Shaders::new();
    if let Err(e) = builtins(&mut items) {
        progress(format!(
            "Some built-in shaders will compile on Xbox ({e:#})"
        ));
    }
    // The UI renderer comes from the kit. No particular display format
    // is required. Identical vertex stages coalesce in the archive.
    if let Some(ui) = ui_shader {
        for pixel in ["fs_main_linear_framebuffer", "fs_main_gamma_framebuffer"] {
            if let Err(e) = bake(
                &mut items,
                ui,
                &[&[Uniform], &[Resource, Sampler]],
                "vs_main",
                Some(pixel),
            ) {
                progress(format!("UI shader {pixel} will compile on Xbox ({e:#})"));
            }
        }
    }
    for (owner, files) in catalog.owners {
        ensure!(!files.encrypted(), "cannot cache encrypted shaders");
        let layer = crate::packing::PackedLayer::new(&owner, files.clone(), "", "");
        for path in files.paths().filter(|p| p.ends_with(".wgsl")) {
            if files.size(path).is_none_or(|size| size > 4 * 1024 * 1024) {
                continue;
            }
            let bytes = files.read(path)?;
            let result = std::str::from_utf8(&bytes)
                .context("invalid WGSL encoding")
                .and_then(|src| {
                    if !src.lines().any(|line| line.trim().starts_with(PIPELINE)) {
                        return asset(&mut items, src);
                    }
                    let root = crate::vfs::VfsPath {
                        mod_id: owner.clone(),
                        path: path.into(),
                    };
                    let source = super::graphics::includes::Source::read(&layer, &root)?;
                    graphics_pipelines(&mut items, &source.text, src)
                });
            if let Err(e) = result {
                progress(format!("{owner}/{path} will compile on Xbox ({e:#})"));
            }
        }
    }
    let bytes = archive::encode(&items).context("invalid or oversized Xbox shader archive")?;
    fs::write(game.join(archive::FILE), bytes)?;
    Ok(items.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sampler_registers_match_the_dx12_root_signature() {
        let options = layout(&[&[Resource, Sampler, Uniform], &[Resource, Sampler]]);
        let comparison = options.sampler_heap_target.comparison_samplers;
        assert_eq!((comparison.space, comparison.register), (0, 2048));
        assert_eq!(
            options.sampler_buffer_binding_map[&hlsl::SamplerIndexBufferKey { group: 1 }].register,
            3
        );
    }

    #[test]
    fn graphics_hint_compiles_both_stages() -> Result<()> {
        let mut items = archive::Shaders::new();
        let wgsl = "@group(1) @binding(0) var<uniform> pos: vec4f;
            @vertex fn start() -> @builtin(position) vec4f { return pos; }
            @fragment fn color() -> @location(0) vec4f { return vec4f(1.0); }";
        graphics_pipelines(&mut items, wgsl, "// whatever:xbox-pipeline start color U")?;
        assert_eq!(items.len(), 2);
        assert!(
            graphics_pipelines(&mut items, wgsl, "// whatever:xbox-pipeline start color X")
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn builtins_compile_and_roundtrip() -> Result<()> {
        let mut items = archive::Shaders::new();
        builtins(&mut items)?;
        ensure!(
            items.len() >= 10,
            "expected shadow, spatial and temporal stages"
        );
        let archive = archive::encode(&items).context("encode")?;
        assert_eq!(archive::decode(&archive).as_ref(), Some(&items));
        Ok(())
    }
}
