use super::*;
use crate::ecs::PointLight;

fn lamp(point: bool) -> LocalLight {
    let light = LocalLight::from_point(
        &PointLight {
            color: [1.; 3],
            intensity: 1.,
            range: 25.,
            mode: Default::default(),
            shadows: true,
            scattering: 0.,
        },
        [3., 1., -7.],
    )
    .expect("light");
    if point {
        light
    } else {
        light.as_spot([0., 0., 0., 1.], 18., 36.)
    }
}

#[test]
fn rejects_partial_point_shadow_sets_and_fills_the_last_spot() {
    let mut plan = Plan::default();
    let mut stats = LightStats::default();
    let mut lights = [
        lamp(false),
        lamp(true),
        lamp(true),
        lamp(false),
        lamp(false),
    ];
    plan.select(&mut lights, &mut stats, true);
    assert_eq!(lights.map(|l| l.shadow), [1., 2., 0., 8., 0.]);
    assert_eq!(stats.shadow_faces, 8);
    assert_eq!(stats.shadow_overflow, 2);
    assert_eq!(plan.views.len(), 8);
    let mut off = [lamp(false), lamp(true)];
    let mut stats = LightStats::default();
    plan.select(&mut off, &mut stats, false);
    assert_eq!(off.map(|l| l.shadow), [0., 0.]);
    assert_eq!(stats.shadow_overflow, 0);
    assert_eq!(stats.shadow_faces, 0);
    assert!(plan.views.is_empty());
}

#[test]
fn projected_depth_covers_every_cube_face_and_cone_boundary() {
    let mut plan = Plan::default();
    let mut stats = LightStats::default();
    let mut lights = [lamp(true), lamp(false)];
    plan.select(&mut lights, &mut stats, true);
    let origin = Vec3::from(lights[0].position);
    for (i, direction) in AXES.into_iter().enumerate() {
        let project = |offset| plan.views[i].project_point3(origin + offset);
        let center = project(direction * 6.);
        assert!(center.truncate().length() < 0.0001);
        assert!(center.z > 0. && center.z < 1.);
        assert!(project(direction * 2.).z < center.z);
        assert!(project(direction * 26.).z > 1.);
        for other in AXES {
            if other.dot(direction) == 0. {
                let edge = project((direction + other) * 8.);
                assert!((0.99..1.).contains(&edge.truncate().abs().max_element()));
            }
        }
    }
    let cone = plan.views[6];
    let edge = cone.project_point3(origin + Vec3::new(36f32.to_radians().tan(), 0., -1.) * 7.);
    assert!((0.99..1.).contains(&edge.x));
    assert!(lights[1].shadow_texel > 0.);
}

#[test]
fn both_shadow_vertex_stages_validate() {
    let module = wgpu::naga::front::wgsl::parse_str(include_str!("shadow_depth.wgsl"))
        .expect("shadow shader");
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("shadow shader contract");
    assert_eq!(module.entry_points.len(), 2);
}
