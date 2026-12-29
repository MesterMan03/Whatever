use super::{atlas::Atlas, cache::Store, *};
use crate::{
    project::Project,
    runtime::RuntimeMode,
    vfs::{DiskLayer, LayeredVfs, Vfs, VfsPath},
};
use ::image::{Rgba, RgbaImage};
use anyhow::{Context, Result};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

struct Tree(PathBuf);
impl Tree {
    fn new() -> Result<Self> {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "whatever-cooking-{}-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Relaxed),
            chrono::Utc::now().timestamp_micros()
        ));
        fs::create_dir(&path)?;
        Ok(Self(path))
    }
    fn project(&self) -> Result<Project> {
        let directory = self.0.join("mods/core");
        fs::create_dir_all(directory.join("assets"))?;
        fs::write(
            self.0.join("whatever.wproject"),
            "schema_version=2\nmods=['mods/core']\n",
        )?;
        fs::write(
            directory.join("mod.toml"),
            "[mod]\nid='core'\nname='Cook'\nversion='1.0.0'\n[game]\nid='cook_test'\n",
        )?;
        Project::open(&self.0)
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn png(rgb: u8) -> RgbaImage {
    RgbaImage::from_pixel(3, 2, Rgba([rgb, 0, 0, 255]))
}

#[test]
fn srgb_energy_transparency_and_odd_edges_survive_mips() -> Result<()> {
    let mut image = RgbaImage::from_pixel(3, 1, Rgba([0, 0, 0, 255]));
    image.put_pixel(1, 0, Rgba([0, 255, 0, 0]));
    image.put_pixel(2, 0, Rgba([255, 0, 0, 255]));
    let recipe = Recipe {
        mipmaps: true,
        ..Default::default()
    };
    let surface = Pixels::from_image(image.clone(), recipe)?;
    assert_eq!(surface.levels, 2);
    assert_eq!(&surface.data[12..], &[188, 0, 0, 170]);
    let data = Pixels::from_image(
        image,
        Recipe {
            color: Color::Linear,
            ..recipe
        },
    )?;
    assert_eq!(&data.data[12..], &[85, 85, 0, 170]);
    let mut bytes = surface.encode()?.context("texture")?;
    assert_eq!(Pixels::decode(&bytes)?.data, surface.data);
    bytes.pop();
    assert!(Pixels::decode(&bytes).is_err());
    Ok(())
}

#[test]
fn sprite_pages_extrude_gutters_and_round_trip_order() -> Result<()> {
    let first = Pixels::from_image(png(12), Recipe::default())?;
    let second = Pixels::from_image(png(59), Recipe::default())?;
    let result = Atlas::pack(&[first, second], 1, 5)?;
    let bytes = result.encode()?.context("atlas")?;
    let atlas = Atlas::decode(&bytes)?;
    assert_eq!(atlas.pages.len(), 2);
    for (i, p) in atlas.pages.iter().enumerate() {
        assert_eq!(p.size, [5, 4]);
        assert!(
            p.data
                .as_chunks::<4>()
                .0
                .iter()
                .all(|c| c[0] == [12, 59][i])
        );
        assert_eq!(atlas.regions[i].uv(p.size), [0.2, 0.25, 0.6, 0.5]);
    }
    assert!(Atlas::decode(&bytes[..bytes.len() - 1]).is_err());
    Ok(())
}

#[test]
fn recipe_dependencies_validate_before_render_and_skip_headless() -> Result<()> {
    let root = Tree::new()?;
    let project = root.project()?;
    let assets = root.0.join("mods/core/assets");
    let mat = assets.join("scene.wmat");
    png(11).save(assets.join("a.png"))?;
    let valid = "version=1\npreload=true\n[settings]\nsize=[2,2]\nmipmaps=true\n[[layers]]\nname='frame'\ntexture='core://a.png'\n";
    for bad in [
        valid.replace("core://", "other://"),
        valid.replace("a.png", "missing.png"),
        valid.replace("a.png", "../a.png"),
        valid.replace("[2,2]", "[0,2]"),
        format!("{valid}[[layers]]\nname='frame'\ntexture='core://a.png'\n"),
    ] {
        fs::write(&mat, bad)?;
        assert!(project.registry(RuntimeMode::Client).is_err());
        assert!(project.registry(RuntimeMode::Server)?.1.cooking().is_none());
    }
    fs::write(&mat, valid)?;
    let report = cook_project(
        &project,
        &CookOptions {
            preload_only: true,
            output: Some(root.0.join("preload")),
            verify: true,
            ..Default::default()
        },
    )?;
    assert_eq!((report.hits, report.misses), (0, 1));
    Ok(())
}

#[test]
fn resolved_sources_reuse_unchanged_artifacts_and_repair_corruption() -> Result<()> {
    let root = Tree::new()?;
    let p = root.project()?;
    let base = root.0.join("mods/core/assets");
    let cache = root.0.join("objects");
    fs::create_dir(&cache)?;
    png(21).save(base.join("a.png"))?;
    png(49).save(base.join("b.png"))?;
    fs::write(
        base.join("cook.toml"),
        "version=1\n[[textures]]\ninclude=['*.png']\nstrategy='atlas'\npreload=true\n",
    )?;
    let cook = |change: bool| -> Result<(usize, usize, usize)> {
        let (_, mut vfs) = p.registry(RuntimeMode::Client)?;
        if change {
            vfs.push_layer(Box::new(DiskLayer::new("other", root.0.clone())));
            vfs.add_override(
                VfsPath::parse("core://a.png").context("source")?,
                VfsPath::parse("other://replacement.png").context("dest")?,
            );
        }
        let assets = vfs.cooking.as_mut().context("assets")?;
        assets.store.root = Some(cache.clone());
        let a = vfs.cooking().context("assets")?;
        let (atlas, _, _) = a.atlas(&vfs, 0)?;
        assert_eq!(atlas.pages[0].data[0], if change { 91 } else { 21 });
        Ok((
            a.store.hits.load(Relaxed),
            a.store.misses.load(Relaxed),
            a.store.repaired.load(Relaxed),
        ))
    };
    assert_eq!(cook(false)?, (0, 3, 0));
    assert_eq!(cook(false)?, (1, 0, 0));
    png(91).save(root.0.join("replacement.png"))?;
    assert_eq!(cook(true)?, (1, 2, 0));
    assert_eq!(cook(false)?, (1, 0, 0));
    for f in fs::read_dir(&cache)? {
        fs::write(f?.path(), b"truncated")?;
    }
    assert_eq!(cook(false)?, (0, 3, 3));
    fs::write(cache.join("keep.txt"), "author")?;
    let mut store = Store::default();
    store.root = Some(cache.clone());
    assert_eq!(store.trim(0)?, 5);
    assert!(cache.join("keep.txt").is_file());
    Ok(())
}

#[test]
fn concurrent_requests_publish_one_complete_object() -> Result<()> {
    let root = Tree::new()?;
    let mut vfs = LayeredVfs::new();
    vfs.push_layer(Box::new(DiskLayer::new("core", root.0.clone())));
    png(17).save(root.0.join("a.png"))?;
    let mut assets = Assets::default();
    assets.store.root = Some(root.0.clone());
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| {
                assert_eq!(
                    assets
                        .pixels(&vfs, "core://a.png", Recipe::default())
                        .expect("image")
                        .data[0],
                    17
                )
            });
        }
    });
    assert_eq!(assets.store.hits.load(Relaxed), 7);
    assert_eq!(assets.store.misses.load(Relaxed), 1);
    Ok(())
}

#[test]
fn static_vertex_fetch_does_not_change_physics_or_material_slots() -> Result<()> {
    let root = Tree::new()?;
    let p = root.project()?;
    let base = root.0.join("mods/core/assets");
    fs::write(
        base.join("cook.toml"),
        "version=1\n[[meshes]]\ninclude=['*.json']\noptimize=true\n",
    )?;
    fs::write(
        base.join("shape.json"),
        r#"{"vertices":[[0,0,0,0,0],[1,0,0,0,0],[0,1,0,0,0],[0,0,0,0,0]],"indices":[0,1,2,3,2,1]}"#,
    )?;
    let (_, mut vfs) = p.registry(RuntimeMode::Client)?;
    vfs.cooking.as_mut().context("plan")?.store.root = Some(root.0.clone());
    let path = "core://shape.json";
    let source = crate::renderer::load_mesh_from_vfs(&vfs, path)?;
    assert_eq!(source.vertices.len(), 4);
    for _ in 0..2 {
        let mesh = crate::renderer::render_mesh(&vfs, path, None)?;
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.indices, [0, 1, 2, 0, 2, 1]);
        assert_eq!(mesh.primitives[0].indices, 0..6);
    }
    assert_eq!(vfs.cooking().context("assets")?.store.hits.load(Relaxed), 1);
    Ok(())
}

#[test]
fn shipped_objects_use_the_same_keys_for_loose_and_packed_inputs() -> Result<()> {
    let root = Tree::new()?;
    let mut p = root.project()?;
    let base = root.0.join("mods/core/assets");
    png(22).save(base.join("a.png"))?;
    p.build.pre_cook = true;
    let out = root.0.join("out");
    crate::packing::pack_project(&p, &out)?;
    let packed = Project::open(&out)?;
    let (_, mut vfs) = packed.registry(RuntimeMode::Client)?;
    vfs.cooking.as_mut().context("plan")?.store.shipped = Some(out.join("packs/cooked"));
    let a = vfs.cooking().context("assets")?;
    assert_eq!(
        a.pixels(&vfs, "core://a.png", Recipe::default())?.data[0],
        22
    );
    assert_eq!(a.store.hits.load(Relaxed), 1);
    assert!(
        vfs.read(&VfsPath::parse("core://a.png").context("path")?)?
            .starts_with(b"\x89PNG")
    );
    Ok(())
}

#[test]
fn material_arrays_match_graphics_level_order_and_reject_mismatches() -> Result<()> {
    use crate::renderer::graphics::Graphics;
    use serde_json::json;
    let root = Tree::new()?;
    let project = root.project()?;
    let base = root.0.join("mods/core/assets");
    png(42).save(base.join("a.png"))?;
    png(99).save(base.join("b.png"))?;
    let src = "version=1\n[settings]\nsize=[3,2]\nmipmaps=true\ncolor='linear'\n[[layers]]\nname='one'\ntexture='core://a.png'\n[[layers]]\nname='two'\ntexture='core://b.png'\n";
    fs::write(base.join("maps.wmat"), src)?;
    let (_, vfs) = project.registry(RuntimeMode::Client)?;
    let mut graphics = Graphics::default();
    let mut texture = |width, height, mips, layers, format: &str| -> Result<u32> {
        let id=graphics.command("core",&vfs,json!({"action":"create","descriptor":{"kind":"texture","width":width,"height":height,"mipLevels":mips,"layers":layers,"format":format}}))?;
        Ok(u32::try_from(id.as_u64().context("missing texture id")?)?)
    };
    let full = texture(3, 2, 2, 2, "rgba8unorm")?;
    let tail = texture(1, 1, 1, 2, "rgba8unorm")?;
    let wrong = [
        texture(3, 2, 2, 1, "rgba8unorm")?,
        texture(3, 2, 2, 2, "rgba8unorm-srgb")?,
        texture(2, 2, 2, 2, "rgba8unorm")?,
        texture(3, 2, 1, 2, "rgba8unorm")?,
    ];
    let load = |id: u32| json!({"action":"loadAsset","id":id,"path":"core://maps.wmat"});
    graphics.command("core", &vfs, load(full))?;
    graphics.command("core", &vfs, load(tail))?;
    let bytes = graphics
        .test_bytes("core", full)
        .context("graphics bytes")?;
    assert_eq!(bytes.len(), 56);
    assert_eq!(bytes[..24], [42, 0, 0, 255].repeat(6));
    assert_eq!(bytes[24..48], [99, 0, 0, 255].repeat(6));
    assert_eq!(bytes[48..], [42, 0, 0, 255, 99, 0, 0, 255]);
    assert_eq!(graphics.test_bytes("core", tail), Some(&bytes[48..]));
    for id in wrong {
        assert!(graphics.command("core", &vfs, load(id)).is_err());
    }
    let assets = vfs.cooking().context("plan")?;
    assert!(
        assets
            .material_bytes(&vfs, "core://maps.wmat", Some("other"), 0)
            .is_err()
    );
    Ok(())
}

#[test]
fn scene_validation_checks_shader_material_pairing() -> Result<()> {
    use crate::scene::{SceneDocument, SceneEntity, validate_references};
    let root = Tree::new()?;
    let p = root.project()?;
    let base = root.0.join("mods/core/assets");
    png(17).save(base.join("a.png"))?;
    fs::write(base.join("flat.wgsl"), "// ordinary 2D\n")?;
    fs::write(
        base.join("array.wgsl"),
        "// whatever:instanced\r\n// whatever:materials\r\n",
    )?;
    fs::write(
        base.join("x.wmat"),
        "version=1\n[settings]\nsize=[2,2]\n[[layers]]\nname='tile'\ntexture='core://a.png'\n",
    )?;
    let (registry, vfs) = p.registry(RuntimeMode::Client)?;
    let owner = &registry.iter().next().context("core")?.manifest;
    let check = |shader: &str, texture: &str| {
        let mut entity = SceneEntity::default();
        entity.components.insert(
            "core:mesh_renderer".into(),
            serde_json::json!({"shader":shader,"texture":texture}),
        );
        validate_references(
            &SceneDocument {
                version: 1,
                entities: vec![entity],
            },
            owner,
            &vfs,
            &Default::default(),
        )
    };
    check("core://array.wgsl", "core://x.wmat")?;
    check("core://flat.wgsl", "core://a.png")?;
    assert!(check("core://flat.wgsl", "core://x.wmat").is_err());
    assert!(check("core://array.wgsl", "core://a.png").is_err());
    Ok(())
}

#[test]
fn a_new_layer_recooks_only_its_pixels_and_keeps_mip_coverage() -> Result<()> {
    let root = Tree::new()?;
    let p = root.project()?;
    let base = root.0.join("mods/core/assets");
    let file = base.join("leaves.wmat");
    png(17).save(base.join("a.png"))?;
    png(25).save(base.join("b.png"))?;
    let recipe = "version=1\npreload=true\n[settings]\nsize=[8,8]\nmipmaps=true\nalpha_coverage=110\nmip_filter='rms'\n[[layers]]\nname='first'\ntexture='core://a.png'\n";
    fs::write(&file, recipe)?;
    let run = || -> Result<Report> {
        let (_, mut vfs) = p.registry(RuntimeMode::Client)?;
        vfs.cooking.as_mut().context("plan")?.store.root = Some(root.0.clone());
        vfs.cooking().context("plan")?.prepare(&vfs, false, None)
    };
    let first = run()?;
    assert_eq!((first.hits, first.misses), (0, 1));
    fs::write(
        &file,
        format!("{recipe}[[layers]]\nname='second'\ntexture='core://b.png'\n"),
    )?;
    let second = run()?;
    assert_eq!((second.hits, second.misses), (1, 1));
    png(35).save(base.join("a.png"))?;
    let third = run()?;
    assert_eq!((third.hits, third.misses), (1, 1));
    let warm = run()?;
    assert_eq!((warm.hits, warm.misses, warm.written), (2, 0, 0));
    Ok(())
}

#[test]
fn startup_transfers_ready_products_to_the_renderer_once() -> Result<()> {
    let root = Tree::new()?;
    let project = root.project()?;
    let base = root.0.join("mods/core/assets");
    png(12).save(base.join("icon.png"))?;
    png(90).save(base.join("sky.png"))?;
    fs::write(
        base.join("triangle.json"),
        r#"{"vertices":[[0,0,0,0,0],[1,0,0,1,0],[0,1,0,0,1]],"indices":[0,1,2]}"#,
    )?;
    fs::write(
        base.join("cook.toml"),
        r#"version=1
[[textures]]
include=["icon.png"]
strategy="atlas"
preload=true
[[textures]]
include=["*.png"]
preload=true
[[meshes]]
include=["triangle.json"]
preload=true
optimize=true
"#,
    )?;
    let (registry, mut vfs) = project.registry(RuntimeMode::Client)?;
    vfs.cooking.as_mut().context("assets")?.store.root = Some(root.0.clone());
    let assets = vfs.cooking().context("assets")?;
    assets.startup(&vfs, &registry, &crate::runtime::StartupProgress::default())?;
    assert_eq!(assets.store.misses.load(Relaxed), 4);
    for hits in [0, 3] {
        assert_eq!(
            assets
                .pixels(&vfs, "core://sky.png", Recipe::default())?
                .data[0],
            90
        );
        assert_eq!(assets.atlas(&vfs, 0)?.0.pages[0].data[0], 12);
        assert_eq!(
            crate::renderer::render_mesh(&vfs, "core://triangle.json", None)?.indices,
            [0, 1, 2]
        );
        assert_eq!(assets.store.hits.load(Relaxed), hits);
    }
    Ok(())
}

#[test]
fn memory_only_players_preload_selected_products_without_a_disk_store() -> Result<()> {
    let root = Tree::new()?;
    let project = root.project()?;
    let base = root.0.join("mods/core/assets");
    png(77).save(base.join("visible.png"))?;
    fs::write(base.join("later.png"), b"deferred source")?;
    fs::write(
        base.join("cook.toml"),
        "version=1\n[[textures]]\ninclude=['visible.png']\npreload=true\n",
    )?;
    let (registry, vfs) = project.registry(RuntimeMode::Client)?;
    let assets = vfs.cooking().context("assets")?;
    assert!(assets.store.root.is_none() && assets.store.shipped.is_none());
    assets.startup(&vfs, &registry, &crate::runtime::StartupProgress::default())?;
    assert_eq!(assets.store.transient.load(Relaxed), 1);
    let pixels = assets.pixels(&vfs, "core://visible.png", Recipe::default())?;
    assert_eq!(pixels.data[0], 77);
    assert_eq!(assets.store.transient.load(Relaxed), 1);
    assert_eq!(assets.store.written.load(Relaxed), 0);
    assert!(
        assets
            .pixels(&vfs, "core://later.png", Recipe::default())
            .is_err()
    );
    Ok(())
}

#[test]
fn fixed_grid_keeps_row_order_blank_tail_and_independent_tiles() -> Result<()> {
    let root = Tree::new()?;
    let project = root.project()?;
    let base = root.0.join("mods/core/assets");
    png(10).save(base.join("first.png"))?;
    png(20).save(base.join("second.png"))?;
    let grid = base.join("cards.wmat");
    let recipe = "version=1\npreload=true\n[grid]\ncolumns=2\ncell=[3,2]\ntiles=['core://first.png','core://second.png','core://first.png']\n";
    for invalid in [
        recipe.replace("columns=2", "columns=0"),
        recipe.replace("[3,2]", "[4294967295,1]"),
        recipe.replace("first.png", "cards.wmat"),
        recipe.replace("preload=true", "settings={mipmaps=true}"),
        recipe.replace("preload=true", "texture='core://second.png'"),
    ] {
        fs::write(&grid, invalid)?;
        assert!(project.registry(RuntimeMode::Client).is_err());
    }
    fs::write(&grid, recipe)?;
    let (_, mut vfs) = project.registry(RuntimeMode::Client)?;
    vfs.cooking.as_mut().context("assets")?.store.root = Some(root.0.clone());
    let assets = vfs.cooking().context("assets")?;
    let uri = "core://cards.wmat";
    let get = || assets.material_bytes(&vfs, uri, Some("core"), 0);
    let bytes = get()?;
    assert_eq!(bytes.len(), 6 * 4 * 4);
    assert_eq!([bytes[0], bytes[12], bytes[48], bytes[60]], [10, 20, 10, 0]);
    assert!(bytes[60..72].iter().all(|&b| b == 0));
    assert_eq!(assets.store.misses.load(Relaxed), 3);
    assert_eq!(get()?, bytes);
    assert_eq!(assets.store.misses.load(Relaxed), 3);
    png(77).save(base.join("second.png"))?;
    let changed = get()?;
    assert_eq!(
        [changed[0], changed[12], changed[48], changed[60]],
        [10, 77, 10, 0]
    );
    assert_eq!(assets.store.misses.load(Relaxed), 5);
    assert!(assets.material_bytes(&vfs, uri, Some("other"), 0).is_err());
    Ok(())
}

#[test]
fn loose_gltf_resolves_external_buffers_and_colors_and_rekeys_packed_models() -> Result<()> {
    let root = Tree::new()?;
    let mut project = root.project()?;
    let base = root.0.join("mods/core/assets");
    fs::create_dir(base.join("props"))?;
    fs::create_dir(base.join("paint"))?;
    let image = base.join("paint/Green glass.png");
    let buffer = base.join("props/data.bin");
    fs::write(
        base.join("cook.toml"),
        "version=1\n[[meshes]]\ninclude=['props/*.gltf']\nscenes=['lamp']\noptimize=true\n",
    )?;
    let doc = serde_json::json!({
        "asset":{"version":"2.0"},
        "buffers":[{"uri":"data.bin","byteLength":60}],
        "bufferViews":[{"buffer":0,"byteLength":36},{"buffer":0,"byteOffset":36,"byteLength":24}],
        "accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":3,"min":[0,0,0],"max":[1,1,0]},
                     {"bufferView":1,"componentType":5126,"type":"VEC2","count":3}],
        "images":[{"uri":"../paint/Green%20glass.png"}],
        "textures":[{"source":0}],
        "materials":[{"name":"jade","pbrMetallicRoughness":{"baseColorTexture":{"index":0}}}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0,"TEXCOORD_0":1},"material":0}]}],
        "nodes":[{"mesh":0}],
        "scenes":[{"nodes":[0],"name":"lamp"}]
    });
    fs::write(base.join("props/lamp.gltf"), serde_json::to_vec(&doc)?)?;
    let geometry = |x: f32| -> Result<()> {
        let data = [x, 0., 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0., 0., 1.];
        Ok(fs::write(
            &buffer,
            data.into_iter()
                .flat_map(f32::to_le_bytes)
                .collect::<Vec<_>>(),
        )?)
    };
    geometry(0.)?;
    png(15).save(&image)?;
    let (_, mut vfs) = project.registry(RuntimeMode::Client)?;
    fs::create_dir(root.0.join("cache"))?;
    vfs.cooking.as_mut().context("plan")?.store.root = Some(root.0.join("cache"));
    let lamp = |vfs: &LayeredVfs| -> Result<(u8, f32)> {
        let mesh = crate::renderer::render_mesh(vfs, "core://props/lamp.gltf", Some("lamp"))?;
        assert_eq!(mesh.materials[0].name.as_deref(), Some("jade"));
        Ok((
            mesh.materials[0].color.get_pixel(0, 0)[0],
            mesh.vertices[0].position[0],
        ))
    };
    assert_eq!(lamp(&vfs)?, (15, 0.));
    assert_eq!(lamp(&vfs)?, (15, 0.));
    png(77).save(&image)?;
    assert_eq!(lamp(&vfs)?, (77, 0.));
    geometry(0.5)?;
    assert_eq!(lamp(&vfs)?, (77, 0.5));
    let store = &vfs.cooking().context("assets")?.store;
    assert_eq!(
        (store.hits.load(Relaxed), store.misses.load(Relaxed)),
        (1, 3)
    );
    let binding = "version=1\nlayer_channel=2\n[settings]\nsize=[2,2]\n[[layers]]\nname='jade'\ntexture='core://paint/Green glass.png'\n";
    fs::write(base.join("glass.wmat"), binding.replace("jade", "brass"))?;
    fs::write(base.join("glass.wgsl"), "// whatever:materials\n")?;
    fs::write(
        base.join("lamp.wprefab"),
        serde_json::to_vec(&serde_json::json!({
            "version":1,"name":"Lantern","entity":{"components":{"core:mesh_renderer":{
                "mesh":"core://props/lamp.gltf","scene":"lamp","texture":"core://glass.wmat","shader":"core://glass.wgsl"
            }}}
        }))?,
    )?;
    let error = cook_project(
        &project,
        &CookOptions {
            verify: true,
            output: Some(root.0.join("invalid")),
            ..Default::default()
        },
    )
    .expect_err("missing slot in prefab");
    let message = format!("{error:#}");
    for context in ["lamp.wprefab", "glass.wmat", "lamp.gltf", "jade"] {
        assert!(message.contains(context), "{message}");
    }
    fs::write(base.join("glass.wmat"), binding)?;
    project.build.pre_cook = true;
    let out = root.0.join("out");
    crate::packing::pack_project(&project, &out)?;
    let packed = Project::open(&out)?;
    let (_, mut mounted) = packed.registry(RuntimeMode::Client)?;
    mounted.cooking.as_mut().context("plan")?.store.shipped = Some(out.join("packs/cooked"));
    assert_eq!(lamp(&mounted)?, (77, 0.5));
    assert_eq!(
        mounted
            .cooking()
            .context("assets")?
            .store
            .hits
            .load(Relaxed),
        1
    );
    fs::remove_file(&buffer)?;
    assert!(lamp(&vfs).is_err());
    Ok(())
}

#[test]
fn startup_prepares_immutable_scenes_but_keeps_live_component_validation() -> Result<()> {
    use crate::{
        ecs::{ComponentDefinition, ComponentField, World},
        runtime::StartupProgress,
        scene::SceneDocument,
        schema::Schema,
    };
    let root = Tree::new()?;
    let project = root.project()?;
    let base = root.0.join("mods/core");
    fs::create_dir(base.join("scenes"))?;
    let recipe = base.join("assets/cook.toml");
    let file = base.join("scenes/room.wscene");
    fs::write(
        &recipe,
        "version=1\npreload_scenes=['scenes/room.wscene']\n",
    )?;
    assert!(project.registry(RuntimeMode::Client).is_err());
    let doc = serde_json::json!({"version":1,"entities":[{"name":"Chair","script_id":"seat","components":{"core:Fabric":{"texture":"core://missing.png"}}}]});
    fs::write(&file, serde_json::to_vec(&doc)?)?;
    let (registry, vfs) = project.registry(RuntimeMode::Client)?;
    let assets = vfs.cooking().context("assets")?;
    assets.startup(&vfs, &registry, &StartupProgress::default())?;
    assert!(assets.prepared_scene("core://scenes/room.wscene").is_some());
    // Simulate a changed file during a running game. The prepared instance stays
    // consistent with its own start, while the next registry sees the edit.
    fs::write(&file, b"broken")?;
    let mut world = World::new();
    let def = ComponentDefinition {
        id: "core:Fabric".into(),
        source: "scripts/fabric.ts".into(),
        export: "Fabric".into(),
        fields: vec![ComponentField {
            name: "texture".into(),
            schema: Schema::Asset,
            default: serde_json::json!(""),
            editor: Default::default(),
        }],
    };
    world.component_types.insert(def.id.clone(), def);
    let load =
        |world: &mut World| SceneDocument::load_checked(&vfs, "core://room", world, &registry);
    let err = load(&mut world).expect_err("missing custom component asset");
    assert!(format!("{err:#}").contains("missing.png"));
    png(20).save(base.join("assets/missing.png"))?;
    let a = load(&mut world)?;
    let b = load(&mut world)?;
    assert_ne!(a.script_ids["seat"], b.script_ids["seat"]);
    let (next, new_vfs) = project.registry(RuntimeMode::Client)?;
    assert!(
        new_vfs
            .cooking()
            .context("assets")?
            .startup(&new_vfs, &next, &StartupProgress::default())
            .is_err()
    );
    Ok(())
}
