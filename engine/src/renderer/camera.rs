use crate::ecs::{CameraComponent, Transform};
use glam::{Mat4, Quat, Vec3};

/// Compute a combined view-projection matrix from an entity's world-space
/// `Transform` and its `CameraComponent`.
///
/// The camera looks in the **-Z** direction of its local frame (right-hand
/// convention, same as wgpu / glam defaults).  `up` is the local +Y axis
/// rotated into world space.
pub fn view_proj_from_entity(transform: &Transform, cam: &CameraComponent, aspect: f32) -> Mat4 {
    let position = Vec3::from(transform.position);
    let [qx, qy, qz, qw] = transform.rotation;
    let rotation = Quat::from_xyzw(qx, qy, qz, qw);
    let forward = rotation * Vec3::NEG_Z;
    let up = rotation * Vec3::Y;

    let view = Mat4::look_at_rh(position, position + forward, up);
    let fovy = cam.fovy_degrees.to_radians();
    let proj = Mat4::perspective_rh(fovy, aspect, cam.znear, cam.zfar);
    proj * view
}

/// The reflected eye and an asymmetric perspective through the rectangle
/// defined by its centre, orientation and full dimensions. Use a right-handed
/// camera looking back into the room, so the existing culling modes still
/// work. The receiving material reverses U exactly once.
pub(super) fn mirror(
    plane: &Transform,
    [width, height]: [f32; 2],
    eye: Vec3,
    far: f32,
) -> Option<(Mat4, Vec3)> {
    let centre = Vec3::from_array(plane.position);
    let rotation = Quat::from_array(plane.rotation);
    if !rotation.is_normalized()
        || !(width > 0. && height > 0.)
        || !width.is_finite()
        || !height.is_finite()
        || !far.is_finite()
    {
        return None;
    }
    let right = rotation * Vec3::X;
    let up = rotation * Vec3::Y;
    let normal = rotation * Vec3::Z;
    let delta = eye - centre;
    let near = normal.dot(delta);
    if !(near > 0.001 && near < far) {
        return None;
    }
    let reflected = eye - (2. * near) * normal;
    // In view coordinates the centre of the aperture is (x,y,-near).
    // Map its edges exactly to NDC +/-1. Clip depth is 0 at the glass
    // and 1 at the far plane, even at grazing incidence.
    let x = right.dot(delta);
    let y = -up.dot(delta);
    let z = far / (near - far);
    let project = Mat4::from_cols(
        glam::Vec4::new(2. * near / width, 0., 0., 0.),
        glam::Vec4::new(0., 2. * near / height, 0., 0.),
        glam::Vec4::new(2. * x / width, 2. * y / height, z, -1.),
        glam::Vec4::new(0., 0., near * z, 0.),
    );
    let vp = project * Mat4::look_to_rh(reflected, normal, up);
    (vp.is_finite() && reflected.is_finite()).then_some((vp, reflected))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirror_edges_are_fixed_and_the_plane_clips_at_all_four_corners() {
        let centre = Vec3::new(12., 1.5, 37.);
        let q = Quat::from_rotation_y(1.7) * Quat::from_rotation_x(-0.2);
        let plane = Transform {
            position: centre.to_array(),
            rotation: q.to_array(),
            ..Default::default()
        };
        for offset in [
            Vec3::new(0., 0., 1.4),
            Vec3::new(-2., 0.7, 0.28),
            Vec3::new(1.7, -0.4, 8.),
        ] {
            let eye = centre + q * offset;
            let (vp, reflected) = mirror(&plane, [1.2, 2.], eye, 90.).expect("visible aperture");
            let expected = centre + q * Vec3::new(offset.x, offset.y, -offset.z);
            assert!(reflected.distance(expected) < 0.00002);
            for x in [-1., 1.] {
                for y in [-1., 1.] {
                    let corner = centre + q * Vec3::new(0.6 * x, y, 0.);
                    let p = vp.project_point3(corner);
                    assert!(
                        p.distance(Vec3::new(-x, y, 0.)) < 0.0002,
                        "{offset:?} {p:?}"
                    );
                }
            }
            assert!(vp.project_point3(centre - q * Vec3::Z * 0.02).z < 0.);
            let inside = vp.project_point3(centre + q * Vec3::Z * 0.02).z;
            assert!(inside > 0. && inside < 1.);
        }
    }

    #[test]
    fn a_sidestep_reveals_new_geometry_and_tracks_the_viewer() {
        let plane = Transform::default();
        let image = |x| {
            let eye = Vec3::new(x, 0., 1.);
            let (vp, _) = mirror(&plane, [2., 2.], eye, 40.).expect("in front");
            let self_image = vp.project_point3(eye);
            assert!((self_image.x + x).abs() < 0.00001);
            -vp.project_point3(Vec3::new(0., 0., 3.)).x
        };
        assert!((image(0.5) - 0.375).abs() < 0.00001);
        assert!(image(-0.5) < image(0.5));
        for eye in [
            Vec3::ZERO,
            Vec3::NEG_Z,
            Vec3::splat(f32::NAN),
            Vec3::Z * 41.,
        ] {
            assert!(mirror(&plane, [2., 2.], eye, 40.).is_none());
        }
        assert!(mirror(&plane, [0., 1.], Vec3::Z, 40.).is_none());
    }
}
