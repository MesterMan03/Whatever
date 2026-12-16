use super::*;
use crate::{
    ecs::{LightVolume, Transform, World},
    renderer::collect_lights,
    vfs::{Vfs, VfsError, VfsPath},
};
use glam::Vec3;
use serde_json::json;

struct Wall;

#[test]
fn scheduled_volume_matches_static_partitions() {
    let mut world = scene("baked", true);
    for volume in world.light_volumes.values_mut() {
        volume.spacing = 0.0625;
    }
    let mut reference = None;
    for i in 0..if std::env::var_os("WHATEVER_PROFILE_BAKE").is_some() {
        14
    } else {
        2
    } {
        let start = std::time::Instant::now();
        let report = if i % 2 == 0 {
            super::bake::previous_bake(&world, &Wall)
        } else {
            bake_lighting(&world, &Wall, BakeQuality::Final, &BakeControl::default())
        }
        .expect("bake");
        let elapsed = start.elapsed();
        let bytes = report.volume.encode().expect("encode");
        assert_eq!(reference.get_or_insert_with(|| bytes.clone()), &bytes);
        if std::env::var_os("WHATEVER_PROFILE_BAKE").is_some() {
            tracing::subscriber::with_default(
                tracing_subscriber::fmt().with_test_writer().finish(),
                || tracing::info!(i, probes = report.volume.samples().len(), ?elapsed, "bake"),
            );
        }
    }
}
impl Vfs for Wall {
    fn read(&self, path: &VfsPath) -> Result<Vec<u8>, VfsError> {
        if !self.exists(path) {
            return Err(VfsError::NotFound(path.as_string()));
        }
        Ok(br#"{"vertices":[[-4,-4,0,0,0],[4,-4,0,0,0],[4,4,0,0,0],[-4,4,0,0,0]],"indices":[0,1,2,0,2,3]}"#.to_vec())
    }
    fn exists(&self, path: &VfsPath) -> bool {
        path.as_string() == "core://wall.json"
    }
    fn list(&self, _: &str, _: &str) -> Result<Vec<String>, VfsError> {
        Ok(Vec::new())
    }
}

fn scene(mode: &str, wall: bool) -> World {
    let mut world = World::new();
    let volume = world.create_entity();
    assert!(world.set_component(
        &volume,
        "core:light_volume",
        json!({
            "size":[2.,2.,2.],"spacing":1.,"asset":"core://room.wlight","indirect":0.55
        })
    ));
    let lamp = world.create_entity();
    world.transforms.insert(
        lamp.index,
        Transform {
            position: [0., 0., 1.5],
            ..Default::default()
        },
    );
    assert!(world.set_component(
        &lamp,
        "core:spot_light",
        json!({
            "range":5.,"intensity":3.,"color":[1.,0.,0.],"mode":mode,
            "outerDegrees":43.,"innerDegrees":20.
        })
    ));
    let obstacle = world.create_entity();
    assert!(world.set_component(
        &obstacle,
        "core:mesh_renderer",
        json!({
            "mesh":"core://wall.json","shader":"core://a.wgsl","bakeOccluder":wall
        })
    ));
    world.transforms.insert(
        obstacle.index,
        Transform {
            position: [0., 0., -0.5],
            ..Default::default()
        },
    );
    world
}

fn build(world: &World) -> BakeReport {
    let control = BakeControl::default();
    let report = bake_lighting(world, &Wall, BakeQuality::Final, &control).expect("bake");
    assert_eq!(control.progress(), (27, 27));
    report
}

#[test]
fn directional_light_and_static_occlusion_survive_encoding() {
    let world = scene("baked", true);
    let frame = collect_lights(&world);
    assert_eq!(frame.local.len(), 0);
    assert_eq!(frame.baked.len(), 1);
    let a = build(&world);
    assert_eq!((a.triangles, a.baked, a.mixed), (2, 1, 0));
    // Probe south of the translated wall looks north toward the light.
    let samples = a.volume.samples();
    assert_ne!(samples[13][4] & 255, 0);
    assert_eq!(samples[13][4] & 0xffff00, 0);
    assert_eq!(samples[4][4] & 0xffffff, 0);
    assert!((126..=129).contains(&(samples[4][4] >> 24)));
    let open = build(&scene("baked", false));
    assert_ne!(open.volume.samples()[4][4] & 255, 0);
    assert_eq!(open.volume.samples()[18][4] & 255, 0); // outside the beam
    let mut bytes = a.volume.encode().expect("encode");
    assert_eq!(bytes, build(&world).volume.encode().expect("repeatable"));
    assert_eq!(BakedVolume::payload(&bytes).expect("load").0, a.volume.grid);
    bytes[102] ^= 4;
    assert!(BakedVolume::payload(&bytes).is_err());
    assert!(BakedVolume::payload(&bytes[..22]).is_err());
}

#[test]
fn mixed_bakes_only_a_bounce_and_realtime_is_excluded() {
    let world = scene("mixed", true);
    let frame = collect_lights(&world);
    assert_eq!(frame.local.len(), 1);
    assert!(frame.baked.is_empty());
    let report = build(&world);
    assert_eq!((report.baked, report.mixed), (0, 1));
    assert_ne!(report.volume.samples()[13][5] & 255, 0);
    assert!(
        build(&scene("mixed", false))
            .volume
            .samples()
            .iter()
            .flatten()
            .all(|w| w & 0xffffff == 0)
    );
    assert!(
        bake_lighting(
            &scene("realtime", true),
            &Wall,
            BakeQuality::Final,
            &Default::default()
        )
        .is_err()
    );
}

#[test]
fn invalid_volume_and_cancelled_bake_are_rejected() {
    for spacing in [0., -1., f32::NAN, 0.00001] {
        assert!(
            Grid::new(
                Vec3::ZERO,
                &LightVolume {
                    spacing,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
    let mut world = scene("baked", true);
    let control = BakeControl::default();
    control.cancel();
    assert!(bake_lighting(&world, &Wall, BakeQuality::Preview, &control).is_err());
    let second = world.create_entity();
    assert!(world.set_component(&second, "core:light_volume", json!({})));
    assert!(bake_lighting(&world, &Wall, BakeQuality::Preview, &Default::default()).is_err());
    world.set_enabled(&second, false);
    assert!(bake_lighting(&world, &Wall, BakeQuality::Preview, &Default::default()).is_ok());
}
