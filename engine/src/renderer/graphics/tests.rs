use super::{Backend, Graphics};
use crate::{
    renderer::{gpu, scene::Uploads},
    vfs::{Vfs, VfsError, VfsPath},
};
use anyhow::{Context, Result};
use serde_json::{Value, json};

const VERTEX: &str = r#"
fn xy(i:u32)->vec2f {
 return array<vec2f,4>(vec2f(-1,-1),vec2f(-1,1),vec2f(1,-1),vec2f(1,1))[i];
}
@vertex fn vs_main(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
 return vec4f(xy(i),0.5,1.0);
}
"#;
struct Shaders;
impl Vfs for Shaders {
    fn read(&self, p: &VfsPath) -> Result<Vec<u8>, VfsError> {
        let text = match p.path.as_str() {
            "stream.bin" => return Ok(vec![7; 16]),
            "parts/main.wgsl" => return Ok(b"// whatever:include \"a.wgsl\"\n// whatever:include \"b.wgsl\"\n@compute @workgroup_size(1) fn cs_main(){let n=f()+g();}".to_vec()),
            "parts/a.wgsl" => return Ok(b" // whatever:include \"lib/base.wgsl\"\r\nfn f()->i32{return k;}".to_vec()),
            "parts/b.wgsl" => return Ok(b"// whatever:include \"lib/base.wgsl\"\nfn g()->i32{return k;}".to_vec()),
            "parts/lib/base.wgsl" => return Ok(b"const k=1;".to_vec()),
            "loop.wgsl" => return Ok(b"// whatever:include \"other.wgsl\"".to_vec()),
            "other.wgsl" => return Ok(b"// whatever:include \"loop.wgsl\"".to_vec()),
            "escape.wgsl" => return Ok(b"// whatever:include \"../scene.wgsl\"".to_vec()),
            "cross.wgsl" => return Ok(b"// whatever:include \"owner://scene.wgsl\"".to_vec()),
            "broken.wgsl" => return Ok(b"// header\n// whatever:include \"typo.wgsl\"".to_vec()),
            "typo.wgsl" => return Ok(b"// first line\n\nfn whoops() { let x = ; }".to_vec()),
            "big.wgsl" => return Ok(b"// whatever:include \"huge.wgsl\"".to_vec()),
            "huge.wgsl" => return Ok(vec![b' ';256*1024]),
            "scene.wgsl" => {
                r#"
                @group(2) @binding(0) var<uniform> light:vec4f;
                @vertex fn lit()->@builtin(position) vec4f {return light;}
                @fragment fn fs_main()->@location(0) vec4f {return light;}
            "#
            }
            "compute.wgsl" => {
                r#"
      @group(0) @binding(0) var<storage,read_write> output:array<f32>;
      @group(0) @binding(1) var<uniform> value:vec4f;
      @compute @workgroup_size(1) fn cs_main(){output[0]=value.x;}
    "#
            }
            "depth.wgsl" => {
                r#"
      @vertex fn depth(@builtin(vertex_index) i:u32,@location(0) z:f32)->@builtin(position) vec4f {
       return vec4f(xy(i),z,1.0);
      }
    "#
            }
            "color.wgsl" => {
                r#"
      @group(1) @binding(0) var z:texture_depth_2d;
      @group(1) @binding(1) var dye:texture_2d<f32>;
      @group(1) @binding(2) var linear:sampler;
      @fragment fn fs_main()->@location(0) vec4f {
       let c=textureSample(dye,linear,vec2f(0.75));
       return vec4f(textureLoad(z,vec2i(1),0),c.gb,1.0);
      }
    "#
            }
            "compare.wgsl" => {
                r#"
      @group(1) @binding(0) var shadow:texture_depth_2d;
      @group(1) @binding(1) var pcf:sampler_comparison;
      @fragment fn fs_main()->@location(0) vec4f {
       return vec4f(textureSampleCompareLevel(shadow,pcf,vec2f(0.5),0.5));
      }
    "#
            }
            "screen.wgsl" => {
                r#"
      @group(1) @binding(0) var image:texture_2d<f32>;
      @fragment fn fs_main()->@location(0) vec4f {return textureLoad(image,vec2i(1),0);}
    "#
            }
            _ => return Err(VfsError::NotFound(p.as_string())),
        };
        Ok(format!("{VERTEX}{text}").into_bytes())
    }
    fn exists(&self, path: &VfsPath) -> bool {
        self.read(path).is_ok()
    }
    fn list(&self, _: &str, _: &str) -> Result<Vec<String>, VfsError> {
        Ok(Vec::new())
    }
}
fn create(g: &mut Graphics, d: Value) -> Result<u32> {
    let id = g.command("test", &Shaders, json!({"action":"create","descriptor":d}))?;
    Ok(u32::try_from(id.as_u64().context("missing graphics ID")?)?)
}
#[test]
fn pipeline_includes_resolve_relative_paths_once_and_report_original_lines() -> Result<()> {
    let descriptor = |path: &str| json!({"kind":"computePipeline","bindings":[],"shader":format!("test://{path}.wgsl")});
    let mut g = Graphics::default();
    create(&mut g, descriptor("parts/main"))?;
    for (name, reason) in [
        ("loop", "cyclic shader"),
        ("escape", "relative WGSL"),
        ("cross", "relative WGSL"),
        ("big", "256 KiB"),
        ("broken", "test://typo.wgsl:3:"),
    ] {
        let err = create(&mut g, descriptor(name)).expect_err("invalid includes must be rejected");
        assert!(format!("{err:#}").contains(reason), "{name} -> {err:#}");
    }
    Ok(())
}
#[test]
fn explicit_compute_validates_ownership_limits_and_pending_lifetime() -> Result<()> {
    let mut graphics = Graphics::default();
    setup(&mut graphics)?;
    let dispatch = |length: u32, groups: u32| json!({"action":"dispatch","buffer":1,"offset":4,"length":length,"steps":[{"id":11,"groups":[groups,1,1]}]});
    assert!(graphics.command("test", &Shaders, dispatch(4, 1)).is_err());
    graphics.command(
        "test",
        &Shaders,
        json!({"action":"enable","id":11,"enabled":false}),
    )?;
    assert!(graphics.command("other", &Shaders, dispatch(4, 1)).is_err());
    for (length, groups) in [(0, 1), (3, 1), (16, 1), (4, 65536), (4, 0)] {
        assert!(
            graphics
                .command("test", &Shaders, dispatch(length, groups))
                .is_err()
        );
    }
    let before = graphics.memory_usage("test", false)["bytes"]
        .as_u64()
        .context("missing size")?;
    graphics.command("test", &Shaders, dispatch(4, 2))?;
    assert_eq!(graphics.memory_usage("test", false)["bytes"], before + 4);
    assert!(graphics.command("test", &Shaders, dispatch(4, 1)).is_err());
    assert!(graphics.poll_compute("other").is_err());
    assert!(graphics.poll_compute("test")?.is_empty());
    assert!(
        graphics
            .command("test", &Shaders, json!({"action":"destroy","id":11}))
            .is_err()
    );
    let job = graphics.0["test"].job.as_ref().context("missing job")?;
    assert!(job.result.set(Ok(vec![1, 2, 3, 4])).is_ok());
    assert_eq!(graphics.poll_compute("test")?, [1, 2, 3, 4]);
    assert!(graphics.poll_compute("test").is_err());
    assert_eq!(graphics.memory_usage("test", false)["bytes"], before);
    Ok(())
}
fn setup(g: &mut Graphics) -> Result<()> {
    let resources = [
        json!({"kind":"buffer","size":16}),
        json!({"kind":"buffer","size":16}),
        json!({"kind":"texture","width":2,"height":2}),
        json!({"kind":"sampler","filter":"nearest"}),
        json!({"kind":"target","width":4,"height":4,"format":"depth32float"}),
        json!({"kind":"target","width":4,"height":4}),
        json!({
            "kind":"computePipeline", "shader":"test://compute.wgsl",
            "bindings":["writeStorage","uniform"]
        }),
        json!({
            "kind":"pipeline", "shader":"test://depth.wgsl", "vertex":"depth",
            "topology":"triangle-strip", "buffers":[{
                "stride":4, "stepMode":"instance",
                "attributes":[{"location":0,"offset":0,"format":"float32"}]
            }]
        }),
        json!({
            "kind":"pipeline", "shader":"test://color.wgsl",
            "topology":"triangle-strip", "bindings":["depth","texture","sampler"]
        }),
        json!({
            "kind":"pipeline", "shader":"test://screen.wgsl",
            "topology":"triangle-strip", "bindings":["texture"]
        }),
        json!({"kind":"computePass","pipeline":7,"bindings":[1,2],"groups":[1,1,1]}),
        json!({
            "kind":"renderPass", "depth":5, "update":"manual",
            "draws":[{"pipeline":8,"buffers":[1],"vertexCount":4}]
        }),
        json!({
            "kind":"renderPass", "color":6, "samples":4,
            "draws":[{"pipeline":9,"bindings":[5,3,4],"vertexCount":4}]
        }),
        json!({"kind":"renderPass","draws":[{"pipeline":10,"bindings":[6],"vertexCount":4}]}),
    ];
    for (n, item) in resources.into_iter().enumerate() {
        assert_eq!(create(g, item)?, (n + 1) as u32);
    }
    g.upload("test", json!({"id":2}), 0.25f32.to_le_bytes().to_vec())?;
    g.upload("test", json!({"id":3}), vec![0; 16])?;
    g.upload(
        "test",
        json!({"id":3,"region":{"x":1,"y":1,"width":1,"height":1}}),
        vec![0, 83, 127, 255],
    )?;
    Ok(())
}
#[test]
fn comparison_sampler_must_match_shader_and_resource() -> Result<()> {
    let mut graphics = Graphics::default();
    setup(&mut graphics)?;
    let sampler = create(
        &mut graphics,
        json!({
            "kind":"sampler","filter":"linear","compare":"less-equal"
        }),
    )?;
    let descriptor = |kind: &str| {
        json!({
            "kind":"pipeline", "shader":"test://compare.wgsl", "bindings":["depth",kind],
            "depthCompare":"equal", "depthWrite":false, "colorWrite":false
        })
    };
    let pipeline = create(&mut graphics, descriptor("comparisonSampler"))?;
    assert!(create(&mut graphics, descriptor("sampler")).is_err());
    let pass = |id: u32| {
        json!({
            "kind":"renderPass","draws":[{"pipeline":pipeline,"bindings":[5,id],"vertexCount":3}]
        })
    };
    assert!(create(&mut graphics, pass(4)).is_err());
    create(&mut graphics, pass(sampler))?;
    assert!(create(&mut graphics, json!({
        "kind":"renderPass","draws":[{"pipeline":9,"bindings":[5,3,sampler],"vertexCount":4}]
    })).is_err());
    assert!(
        create(
            &mut graphics,
            json!({
                "kind":"surface","name":"test:wrong-sampler","texture":6,"sampler":sampler
            })
        )
        .is_err()
    );
    Ok(())
}
#[test]
fn rejects_stale_handles_feedback_bad_ranges_and_cross_mod_access() -> Result<()> {
    let mut g = Graphics::default();
    let target = create(&mut g, json!({"kind":"target","width":4,"height":4}))?;
    assert!(
        create(
            &mut g,
            json!({"kind":"renderPass","visibility":"camera","color":target,"draws":[]})
        )
        .is_err()
    );
    assert!(
        create(
            &mut g,
            json!({"kind":"renderPass","visibility":"invalid","draws":[]})
        )
        .is_err()
    );
    let mut g = Graphics::default();
    for samples in [0, 2, 4, 8] {
        assert!(
            create(
                &mut g,
                json!({"kind":"renderPass","samples":samples,"draws":[]})
            )
            .is_err()
        );
    }
    setup(&mut g)?;
    for bad in [
        json!({"kind":"buffer","size":0}),
        json!({"kind":"target","width":4294967295u32,"height":1}),
        json!({"kind":"texture","format":"depth32float","width":2,"height":2}),
        json!({"kind":"pipeline","shader":"other://screen.wgsl","bindings":["texture"]}),
        json!({"kind":"pipeline","shader":"test://screen.wgsl","bindings":["depth"]}),
        json!({"kind":"computePass","pipeline":7,"bindings":[1,1],"groups":[1,1,1]}),
        json!({"kind":"computePass","pipeline":7,"bindings":[1,2],"groups":[65535,65535,1]}),
        json!({"kind":"renderPass","depth":6,"draws":[]}),
        json!({"kind":"renderPass","update":"manual","draws":[]}),
        json!({"kind":"renderPass","draws":[{"pipeline":10,"bindings":[5],"vertexCount":4}]}),
    ] {
        assert!(create(&mut g, bad.clone()).is_err(), "{bad}")
    }
    for bad in [
        json!({"action":"destroy","id":1}),
        json!({"action":"draws","id":14,"draws":[{"pipeline":10,"bindings":[6],"indices":{"buffer":2,"count":5}}]}),
        json!({"action":"draws","id":14,"draws":[{"pipeline":10,"bindings":[6],"indices":{"buffer":2,"count":4},"vertexCount":4}]}),
        json!({"action":"draws","id":13,"draws":[{"pipeline":10,"bindings":[6],"vertexCount":4}]}),
        json!({"action":"draws","id":12,"draws":[{"pipeline":8,"buffers":[1],"vertexCount":4,"instanceCount":5}]}),
        json!({"action":"draws","id":14,"draws":[{"pipeline":10,"bindings":[6],"firstVertex":4294967295u32,"vertexCount":4}]}),
    ] {
        assert!(g.command("test", &Shaders, bad).is_err())
    }
    assert!(g.upload("other", json!({"id":2}), vec![0; 16]).is_err());
    assert!(
        g.upload("test", json!({"id":2,"offset":1}), vec![0; 4])
            .is_err()
    );
    assert!(
        g.upload(
            "test",
            json!({"id":3,"region":{"x":2,"y":0,"width":1,"height":1}}),
            vec![0; 4]
        )
        .is_err()
    );
    let snapshot = g.clone();
    g.command("test", &Shaders, json!({"action":"destroy","id":14}))?;
    assert!(
        g.command("test", &Shaders, json!({"action":"destroy","id":14}))
            .is_err()
    );
    assert!(snapshot.0["test"].rows.contains_key(&14));
    assert_eq!(create(&mut g, json!({"kind":"sampler"}))?, 15);
    // Even after the compute pass is gone its output stays GPU-owned until a full replacement.
    g.command("test", &Shaders, json!({"action":"destroy","id":11}))?;
    assert!(g.upload("test", json!({"id":1}), vec![1; 4]).is_err());
    g.upload("test", json!({"id":1}), vec![1; 16])?;
    g.upload("test", json!({"id":1}), vec![1; 4])?;
    Ok(())
}

#[test]
fn large_stream_edits_keep_untouched_pages_across_snapshots() -> Result<()> {
    use super::memory::PAGE;
    let mut g = Graphics::default();
    let size = 16 * PAGE + 4;
    let id = create(&mut g, json!({"kind":"buffer","size":size}))?;
    g.upload("test", json!({"id":id}), vec![9; size])?;
    g.upload("test", json!({"id":id,"offset":15*PAGE+4}), vec![6; PAGE])?;
    let old = g.clone();
    g.upload("test", json!({"id":id,"offset":16*PAGE}), vec![2; 4])?;
    let pages = &g.0["test"].rows[&id].data.pages;
    let previous = &old.0["test"].rows[&id].data.pages;
    assert!(pages[0].is_none());
    assert!(std::sync::Arc::ptr_eq(
        pages[15].as_ref().context("missing page")?,
        previous[15].as_ref().context("missing previous")?
    ));
    assert_eq!(
        &pages[15].as_ref().context("missing data")?[..5],
        &[9, 9, 9, 9, 6]
    );
    assert_eq!(previous[16].as_deref(), Some(&vec![6; 4]));
    assert_eq!(pages[16].as_deref(), Some(&vec![2; 4]));
    g.upload("test", json!({"id":id}), vec![3; size])?;
    assert!(g.0["test"].rows[&id].data.pages.is_empty());
    Ok(())
}

#[test]
fn rectangular_uploads_survive_skipped_frames_and_compaction() -> Result<()> {
    let mut g = Graphics::default();
    let id = create(
        &mut g,
        json!({"kind":"texture","width":4,"height":3,"format":"rg8unorm"}),
    )?;
    g.upload("test", json!({"id":id}), vec![0; 24])?;
    let old = g.clone();
    for x in [0, 2, 1] {
        g.upload(
            "test",
            json!({"id":id,"region":{"x":x,"y":1,"width":2,"height":2}}),
            vec![x + 1; 8],
        )?;
    }
    assert_eq!(
        g.test_bytes("test", id),
        Some(
            [
                0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 2, 2, 2, 2, 3, 3, 1, 1, 2, 2, 2, 2, 3, 3
            ]
            .as_slice()
        )
    );
    assert_eq!(old.test_bytes("test", id), Some([0; 24].as_slice()));
    Ok(())
}

#[test]
#[ignore = "requires a wgpu adapter"]
fn compute_to_instanced_shadow_to_color_to_scene() -> Result<()> {
    let rt = tokio::runtime::Builder::new_current_thread().build()?;
    let instance = wgpu::Instance::default();
    let adapter = rt.block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, queue) =
        rt.block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let layout = gpu::camera_layout(&device);
    let uniform = gpu::buffer(&device, "test camera", 112, wgpu::BufferUsages::UNIFORM);
    let camera = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }],
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut desc = gpu::Image::target([4, 4], format, 1, false);
    desc.usage |= wgpu::TextureUsages::COPY_SRC;
    let output = desc.create(&device, "graphics readback", &[]);
    let view = output.create_view(&Default::default());
    let depth = gpu::Image::target([4, 4], wgpu::TextureFormat::Depth32Float, 1, false)
        .create(&device, "test depth", &[])
        .create_view(&Default::default());
    let msaa = gpu::Image::target([4, 4], format, 4, false)
        .create(&device, "test MSAA", &[])
        .create_view(&Default::default());
    let msaa_depth = gpu::Image::target([4, 4], wgpu::TextureFormat::Depth32Float, 4, false)
        .create(&device, "test MSAA depth", &[])
        .create_view(&Default::default());
    let read = gpu::buffer(&device, "readback", 256, wgpu::BufferUsages::MAP_READ);
    let mut backend = Backend::default();
    setup(&mut backend.source)?;
    for visibility in ["camera", "both"] {
        create(
            &mut backend.source,
            json!({
                "kind":"renderPass","visibility":visibility,
                "draws":[{"pipeline":10,"bindings":[6],"vertexCount":4}]
            }),
        )?;
    }
    let material = gpu::texture_layout(&device);
    for (name, texture) in [("other:output", 6), ("test:depth", 5)] {
        assert!(
            create(
                &mut backend.source,
                json!({"kind":"surface","name":name,"texture":texture,"sampler":4})
            )
            .is_err()
        );
    }
    let surface = create(
        &mut backend.source,
        json!({"kind":"surface","name":"test:output","texture":6,"sampler":4}),
    )?;
    // A dense 80-byte instance stream and 2K atlas. Only the initial upload and
    // individual edits should reach the queue, even when the main MSAA changes.
    let stream = create(&mut backend.source, json!({"kind":"buffer","size":10<<20}))?;
    let atlas = create(
        &mut backend.source,
        json!({"kind":"texture","width":2048,"height":2048}),
    )?;
    backend
        .source
        .upload("test", json!({"id":stream}), vec![0; 10 << 20])?;
    backend
        .source
        .upload("test", json!({"id":atlas}), vec![0; 16 << 20])?;
    for (frame, expected) in [64u8, 64, 191, 191, 191].into_iter().enumerate() {
        let g = &mut backend.source;
        if frame == 1 {
            g.upload("test", json!({"id":stream,"offset":80*131071}), vec![7; 80])?;
            g.upload(
                "test",
                json!({"id":atlas,"region":{"x":2016,"y":2047,"width":32,"height":1}}),
                vec![19; 128],
            )?;
            g.upload("test", json!({"id":2}), 0.75f32.to_le_bytes().to_vec())?;
        }
        if frame == 2 {
            let indices = create(g, json!({"kind":"buffer","size":8}))?;
            g.upload("test", json!({"id":indices}), vec![0, 0, 1, 0, 2, 0, 3, 0])?;
            g.command(
                "test",
                &Shaders,
                json!({
                    "action":"draws","id":14,
                    "draws":[{
                        "pipeline":10,"bindings":[6],
                        "indices":{"buffer":indices,"format":"uint16","count":4}
                    }]
                }),
            )?;
            assert!(
                g.command("test", &Shaders, json!({"action":"destroy","id":indices}))
                    .is_err()
            );
            g.command("test", &Shaders, json!({"action":"invalidate","id":12}))?;
        }
        if frame == 3 {
            g.command("test", &Shaders, json!({"action":"destroy","id":surface}))?;
        }
        let mut stats = Uploads::default();
        let multisampled = frame >= 3;
        backend.sync(
            &device,
            &queue,
            [&layout, &material, &layout],
            format,
            if multisampled { 4 } else { 1 },
            &mut stats,
        );
        assert_eq!(backend.surface("test:output").is_some(), frame < 3);
        assert_eq!(stats.bytes, [(26 << 20) + 24, 4 + 80 + 128, 8, 0, 0][frame]);
        let mut encoder = device.create_command_encoder(&Default::default());
        assert_eq!(
            backend.encode(&device, &mut encoder, &camera, None),
            [2, 1, 2, 1, 1][frame]
        );
        {
            let mut pass = gpu::Pass {
                color: Some((&view, wgpu::LoadOp::Clear(wgpu::Color::BLACK))),
                depth: Some((if multisampled { &msaa_depth } else { &depth }, 1.)),
                msaa: multisampled.then_some(&msaa),
                ..Default::default()
            }
            .begin(&mut encoder, "test scene");
            assert_eq!(backend.draw_scene(&mut pass, &camera, false, None), 2);
        }
        {
            let mut pass = gpu::Pass {
                color: Some((&view, wgpu::LoadOp::Clear(wgpu::Color::BLACK))),
                depth: Some((&depth, 1.)),
                ..Default::default()
            }
            .begin(&mut encoder, "single sample camera feed");
            assert_eq!(backend.draw_scene(&mut pass, &camera, true, None), 2);
        }
        encoder.copy_texture_to_buffer(
            output.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::Wait)?;
        rx.recv()??;
        assert_eq!(
            &read.slice(..).get_mapped_range()[..4],
            &[expected, 83, 127, 255]
        );
        read.unmap();
    }
    Ok(())
}

#[test]
fn sdk_shaders_and_baked_buffers_respect_ownership() -> Result<()> {
    let manifest: crate::mods::ModManifest = serde_json::from_value(json!({
        "mod":{"id":"test","name":"Client","version":"1.0.0"},
        "dependencies":{"sdk":"*"}
    }))?;
    let mut g = Graphics::default();
    let shader = json!({"action":"create","descriptor":{"kind":"pipeline","shader":"sdk://scene.wgsl","vertex":"lit"}});
    assert!(g.command("test", &Shaders, shader.clone()).is_err());
    g.command_with_manifest("test", Some(&manifest), &Shaders, shader, false)?;
    let target = create(&mut g, json!({"kind":"target","width":2,"height":2}))?;
    assert!(
        create(
            &mut g,
            json!({"kind":"renderPass","color":target,"draws":[{"pipeline":1,"vertexCount":3}]})
        )
        .is_err()
    );
    create(
        &mut g,
        json!({"kind":"renderPass","draws":[{"pipeline":1,"vertexCount":3}]}),
    )?;
    let id = create(&mut g, json!({"kind":"buffer","size":16}))?;
    let load = |id: u32, path: &str| json!({"action":"loadAsset","id":id,"path":path});
    assert!(
        g.command("test", &Shaders, load(id, "sdk://stream.bin"))
            .is_err()
    );
    assert!(
        g.command("test", &Shaders, load(target, "test://stream.bin"))
            .is_err()
    );
    let short = create(&mut g, json!({"kind":"buffer","size":4}))?;
    assert!(
        g.command("test", &Shaders, load(short, "test://stream.bin"))
            .is_err()
    );
    let previous = g.clone();
    assert!(g.static_inputs() && g.same_snapshot(&previous));
    g.command("test", &Shaders, load(id, "test://stream.bin"))?;
    assert!(!g.same_snapshot(&previous));
    assert_eq!(g.test_bytes("test", id), Some([7; 16].as_slice()));
    Ok(())
}

#[test]
fn array_mips_validate_complete_layers_sampler_and_texture_assets() -> Result<()> {
    let mut g = Graphics::default();
    let id = create(
        &mut g,
        json!({"kind":"texture","width":4,"height":2,"layers":2,"mipLevels":3,"format":"rg8unorm"}),
    )?;
    // 4x2, 2x1, 1x1 with two layers, two channels each.
    g.upload("test", json!({"id":id}), vec![1; 44])?;
    assert!(g.upload("test", json!({"id":id}), vec![0; 32]).is_err());
    assert!(
        g.upload(
            "test",
            json!({"id":id,"region":{"x":0,"y":0,"width":1,"height":1}}),
            vec![0; 2]
        )
        .is_err()
    );
    for d in [
        json!({"kind":"target","width":4,"height":4,"layers":2}),
        json!({"kind":"texture","width":4,"height":4,"mipLevels":4}),
        json!({"kind":"sampler","filter":"nearest","anisotropy":2}),
        json!({"kind":"sampler","filter":"linear","anisotropy":17}),
        json!({"kind":"texture","width":2,"height":2,"history":true}),
    ] {
        assert!(create(&mut g, d).is_err());
    }
    create(
        &mut g,
        json!({"kind":"sampler","filter":"linear","anisotropy":8}),
    )?;
    let stream = create(
        &mut g,
        json!({"kind":"texture","width":2,"height":1,"layers":2}),
    )?;
    g.command(
        "test",
        &Shaders,
        json!({"action":"loadAsset","id":stream,"path":"test://stream.bin"}),
    )?;
    assert_eq!(g.test_bytes("test", stream), Some([7; 16].as_slice()));
    Ok(())
}

#[test]
fn history_allows_prior_frame_reads_but_still_has_one_writer_and_no_feedback() -> Result<()> {
    for history in [false, true] {
        let mut g = Graphics::default();
        let old = create(
            &mut g,
            json!({"kind":"target","width":2,"height":2,"history":history}),
        )?;
        let out = create(&mut g, json!({"kind":"target","width":2,"height":2}))?;
        let pipeline = create(
            &mut g,
            json!({"kind":"pipeline","shader":"test://screen.wgsl","bindings":["texture"]}),
        )?;
        let pass = |input: u32, color: u32| json!({"kind":"renderPass","color":color,"draws":[{"pipeline":pipeline,"bindings":[input],"vertexCount":3}]});
        assert!(create(&mut g, pass(old, old)).is_err());
        create(&mut g, pass(old, out))?;
        assert_eq!(create(&mut g, pass(out, old)).is_ok(), history);
        assert!(create(&mut g, pass(out, old)).is_err());
    }
    Ok(())
}

#[test]
fn graphics_budget_is_host_selected_and_tracks_destroyed_targets() -> Result<()> {
    let mut g = Graphics::default();
    let image =
        json!({"action":"create","descriptor":{"kind":"target","width":4096,"height":4096}});
    for _ in 0..2 {
        g.command("test", &Shaders, image.clone())?;
    }
    assert_eq!(g.memory_usage("test", false)["bytes"], 128 << 20);
    assert!(g.command("test", &Shaders, image.clone()).is_err());
    let id = g.command_with_manifest("test", None, &Shaders, image, true)?;
    assert_eq!(
        g.memory_usage("test", true),
        json!({"bytes":192 << 20,"resources":3,"limit":768 << 20})
    );
    assert_eq!(g.memory_usage("other", true)["bytes"], 0);
    g.command("test", &Shaders, json!({"action":"destroy","id":id}))?;
    assert_eq!(g.memory_usage("test", false)["resources"], 2);
    Ok(())
}
