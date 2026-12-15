use super::*;

fn make(x: f32, y: f32, z: f32, range: f32) -> LocalLight {
    LocalLight::from_point(
        &PointLight {
            range,
            intensity: 1.,
            color: [1.; 3],
            mode: Default::default(),
            shadows: false,
            scattering: 0.,
        },
        [x, y, z],
    )
    .expect("finite light")
}
fn camera() -> Mat4 {
    Mat4::perspective_rh(1.2, 16. / 9., 0.035, 360.)
}
fn candidates(cluster: &Clusters, vp: Mat4, target: Vec3) -> Vec<usize> {
    let p = vp * target.extend(1.);
    let x = ((p.x / p.w * 0.5 + 0.5) * COLS as f32) as usize;
    let y = ((0.5 - p.y / p.w * 0.5) * ROWS as f32) as usize;
    let row = Vec4::from_array(std::array::from_fn(|i| f32::from_bits(cluster.mask[8 + i])));
    let inv_w = row.dot(p / p.w);
    let slice = ((16. - 4. * inv_w.log2()).clamp(0., 63.)) as usize;
    let stride = cluster.mask[6] as usize;
    let a = HEADER + (y * COLS + x) * stride;
    let b = HEADER + (ROWS * COLS + slice) * stride;
    let mut groups = cluster.mask[a] & cluster.mask[b];
    let mut indices = Vec::new();
    while groups != 0 {
        let group = groups.trailing_zeros() as usize;
        let mut bits = cluster.mask[a + 1 + group] & cluster.mask[b + 1 + group];
        while bits != 0 {
            indices.push(group * 32 + bits.trailing_zeros() as usize);
            bits &= bits - 1;
        }
        groups &= groups - 1;
    }
    indices
}

#[test]
fn legacy_abi_cluster_masks_and_dense_overflow() {
    assert_eq!(size_of::<GpuLightingData>(), 416);
    assert_eq!(size_of::<LocalLight>(), 64);
    let mut grid = Clusters::default();
    for n in [0, 1, 7, 8, 9, 31, 32, 33, 65, 191, 397, 1024, 1103] {
        let local = (0..n)
            .rev()
            .map(|i| (i as u32, make(0., 0., -5., 0.4)))
            .collect();
        let data = FrameLights {
            local,
            ..Default::default()
        };
        let legacy = grid.prepare(&data, camera(), Vec3::ZERO, [40, 55, 1280, 720], false);
        assert_eq!(legacy.point_light_count, n.min(8) as u32);
        assert_eq!(grid.stats.visible, n.min(LIGHT_LIMIT) as u32);
        assert_eq!(grid.stats.overflow, n.saturating_sub(LIGHT_LIMIT) as u32);
        assert_eq!(grid.mask[0], 40f32.to_bits());
        assert_eq!(
            candidates(&grid, camera(), Vec3::new(0., 0., -5.)),
            (0..n.min(LIGHT_LIMIT)).collect::<Vec<_>>()
        );
        assert!(candidates(&grid, camera(), Vec3::new(0., 0., -50.)).is_empty());
        assert!(candidates(&grid, camera(), Vec3::new(4., 0., -5.)).is_empty());
        assert!(grid.mask.len() as u64 * 4 <= MASK_BYTES);
    }
}
#[test]
fn rotated_camera_and_spotlight_reject_unrelated_rooms() {
    let eye = Vec3::new(100., 1., 20.);
    let vp = camera() * Mat4::look_at_rh(eye, eye + Vec3::X, Vec3::Y);
    let lamp = make(102., 1., 20., 16.).as_spot(
        Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2).to_array(),
        10.,
        20.,
    );
    let src = FrameLights {
        local: vec![
            (0, make(101., 1., 60., 0.5)),
            (1, make(95., 1., 20., 1.)),
            (2, lamp),
            (3, make(502., 1., 20., 1.)),
        ],
        ..Default::default()
    };
    let mut grid = Clusters::default();
    let legacy = grid.prepare(&src, vp, eye, [0, 0, 320, 240], false);
    assert_eq!(grid.stats.visible, 1);
    assert_eq!(legacy.point_light_count, 0);
    assert!(Vec3::from(lamp.direction).dot(Vec3::X) > 0.999);
    assert_eq!(candidates(&grid, vp, eye + Vec3::X * 17.9), [0]);
}

#[test]
fn keep_a_receding_spotlight_in_its_depth_slice() {
    let eye = Vec3::new(48., 1.7, 104.7);
    let vp = camera() * Mat4::look_at_rh(eye, eye + Vec3::X, Vec3::Y);
    let mut grid = Clusters::default();
    for distance in [3., 12., 41., 86., 115.] {
        let lamp = make(eye.x + distance, 0.7, 111., 74.).as_spot(
            Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2).to_array(),
            12.,
            28.,
        );
        let src = FrameLights {
            local: vec![(0, lamp)],
            ..Default::default()
        };
        grid.prepare(&src, vp, eye, [26, 34, 1280, 720], false);
        let road = Vec3::from(lamp.position) + Vec3::new(12., -0.7, 0.);
        assert_eq!(candidates(&grid, vp, road), [0]);
        assert!(candidates(&grid, vp, eye + Vec3::X).is_empty());
    }
}

#[test]
fn visible_samples_never_lose_their_source() {
    let vp = camera();
    let view = View::new(vp);
    for angle in [1., 35., 45., 67., 89.] {
        for depth in [0.05, 0.12, 0.8, 1., 2., 6., 32., 64., 300.] {
            for i in -12..=12 {
                let target = Vec3::new(i as f32 * depth * 0.1, depth * 0.13, -depth);
                let shade = vp * target.extend(1.);
                if shade.x.abs() >= shade.w {
                    continue;
                }
                let pos = target + Vec3::Z * 0.91;
                let lamp =
                    make(pos.x, pos.y, pos.z, 1.).as_spot(Quat::IDENTITY.to_array(), 0., angle);
                for light in [lamp, make(pos.x, pos.y, pos.z, 1.)] {
                    let cells = view.cells(&light).expect("intersects visible receiver");
                    let x = ((shade.x / shade.w * 0.5 + 0.5) * COLS as f32) as usize;
                    let y = ((0.5 - shade.y / shade.w * 0.5) * ROWS as f32) as usize;
                    let z = (16. - 4. * shade.w.recip().log2()).clamp(0., 63.) as usize;
                    for (n, (a, b)) in [(x, cells.x), (y, cells.y), (z, cells.z)] {
                        assert!(
                            (a..=b).contains(&n),
                            "{cells:?} receiver {target:?} lost cell {n}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn shader_contract_accepts_diagnostics_and_iterators() {
    let src = super::super::expand_shader(
        "// whatever:clustered\n@fragment fn fs_main(@builtin(position) pos: vec4f) -> @location(0) vec4f { return vec4f(weLightHeatmap(pos),1.); }",
    );
    let module = wgpu::naga::front::wgsl::parse_str(&src).expect("parse clustered WGSL");
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("validate clustered WGSL");
}
