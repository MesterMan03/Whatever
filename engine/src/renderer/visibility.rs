//! Conservative mesh and sprite rejection for shaders that opt in to ordinary geometry
//! bounds. Runs on the same interpolated pose used for the vertex stream.
use super::Vertex;
use crate::ecs::Transform;
use glam::{Mat3A, Mat4, Quat, Vec3A, Vec4};

pub(super) fn enabled(src: &[u8]) -> bool {
    src.split(|c| *c == b'\n')
        .take(8)
        .any(|line| line.trim_ascii() == b"// whatever:frustum-cull")
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    pub(super) center: Vec3A,
    pub(super) radius: Vec3A,
}

impl Bounds {
    pub fn from_vertices(vertices: &[Vertex]) -> Option<Self> {
        let mut min = Vec3A::splat(f32::INFINITY);
        let mut max = -min;
        for vertex in vertices {
            let p = Vec3A::from_array(vertex.position);
            if !p.is_finite() {
                return None;
            }
            min = min.min(p);
            max = max.max(p);
        }
        let center = (max + min) * 0.5;
        let radius = (max - min) * 0.5;
        (center.is_finite() && radius.is_finite()).then_some(Self { center, radius })
    }
    /// A weighted skin lies within the union of its transformed source
    /// boxes. Include the ordinary model transform for unbound primitives.
    pub fn include_poses(
        self,
        root: &Transform,
        poses: impl Iterator<Item = glam::Affine3A>,
    ) -> Option<Self> {
        let base = self.transform(root)?;
        let mut min = base.center - base.radius;
        let mut max = base.center + base.radius;
        for pose in poses {
            let center = pose.transform_point3a(self.center);
            let radius = pose.matrix3.abs() * self.radius;
            if !(center.is_finite() && radius.is_finite()) {
                return None;
            }
            min = min.min(center - radius);
            max = max.max(center + radius);
        }
        let center = (max + min) * 0.5;
        let radius = (max - min) * 0.5;
        (center.is_finite() && radius.is_finite()).then_some(Self { center, radius })
    }

    pub fn transform(self, pose: &Transform) -> Option<Self> {
        let q = Quat::from_array(pose.rotation);
        if !q.is_normalized() {
            return None;
        }
        let rotation = Mat3A::from_quat(q);
        let scale = Vec3A::from_array(pose.scale);
        let center = Vec3A::from_array(pose.position) + rotation * (self.center * scale);
        let radius = rotation.abs() * (self.radius * scale.abs());
        (center.is_finite() && radius.is_finite()).then_some(Self { center, radius })
    }
}

pub(super) struct Frustum(pub(super) [Vec4; 6]);
impl Frustum {
    pub fn new(vp: Mat4) -> Self {
        let [x, y, z, w] = vp.transpose().to_cols_array_2d().map(Vec4::from_array);
        // wgpu clip space is [-w,w] in X and Y, [0,w] in Z.
        Self([w + x, w - x, w + y, w - y, z, w - z])
    }
    #[inline]
    pub fn contains(&self, bounds: Option<Bounds>) -> bool {
        let Some(Bounds { center, radius }) = bounds else {
            return true;
        };
        let p = center.extend(1.);
        // Pad for float roundoff after rotation and projection. Never
        // reject geometry just touching a clip plane or enclosing the eye.
        let margin = radius + center.abs() * 0.000002 + Vec3A::splat(0.0001);
        for plane in &self.0 {
            if plane.dot(p) < -plane.abs().dot(margin.extend(0.)) {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use glam::Vec3;
    fn vertex(position: [f32; 3]) -> Vertex {
        Vertex {
            position,
            ..Vertex::zeroed()
        }
    }
    #[test]
    fn intersecting_planes_reflections_and_rotations_are_conservative() {
        let bounds = Bounds::from_vertices(&[vertex([-1., -2., -3.]), vertex([3., 1., 2.])])
            .expect("bounds");
        for i in 0..36 {
            let q =
                Quat::from_rotation_y((i as f32 * 10.).to_radians()) * Quat::from_rotation_x(0.4);
            let scale = Vec3::new(-1.2, 0.3, 1.8);
            let offset = Vec3::new(0.12, 3., -4.);
            let pose = Transform {
                position: offset.to_array(),
                scale: scale.to_array(),
                rotation: q.to_array(),
            };
            let world = bounds.transform(&pose).expect("pose");
            for x in [-1., 3.] {
                for y in [-2., 1.] {
                    for z in [-3., 2.] {
                        let p = offset + q * (scale * Vec3::new(x, y, z));
                        assert!(
                            (Vec3A::from(p) - world.center)
                                .abs()
                                .cmple(world.radius + Vec3A::splat(1.0e-5))
                                .all()
                        );
                    }
                }
            }
        }
        let view = Frustum::new(Mat4::perspective_rh(1.2, 1.8, 0.1, 100.));
        let sphere = |x, y, z, r| {
            Some(Bounds {
                center: Vec3A::new(x, y, z),
                radius: Vec3A::splat(r),
            })
        };
        assert!(!view.contains(sphere(0., 0., 12., 0.5)));
        assert!(!view.contains(sphere(0., 0., -101., 0.5)));
        assert!(!view.contains(sphere(11., 0., -2., 1.)));
        assert!(!view.contains(sphere(0., 6., -2., 1.)));
        assert!(view.contains(sphere(0., 0., 0., 0.1)));
        assert!(view.contains(sphere(5., 0., -2., 1.5)));
        assert!(view.contains(sphere(0., 0., -101., 1.)));
        assert!(view.contains(sphere(0., 0., 0., 100.)));
        assert!(view.contains(None));
        let ortho = Frustum::new(Mat4::orthographic_rh(-3., 3., -2., 2., 0.1, 30.));
        assert!(ortho.contains(sphere(-3.5, 0., -7., 0.5)));
        assert!(!ortho.contains(sphere(-3.7, 0., -7., 0.5)));
        assert!(Bounds::from_vertices(&[]).is_none());
        assert!(Bounds::from_vertices(&[vertex([f32::NAN, 0., 0.])]).is_none());
    }
    #[test]
    fn marker_is_explicit_and_independent_of_instancing() {
        assert!(!enabled(b"// whatever:instanced-opaque\n"));
        assert!(enabled(
            b"// whatever:instanced\n// whatever:frustum-cull\r\n"
        ));
        assert!(!enabled(b"// whatever:frustum-cull-more"));
    }
}
