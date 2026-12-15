//! Clip the physical aperture to the camera before choosing a texture or
//! building the reflected frustum. Testing projected corners alone loses a
//! window when the viewer gets close enough for it to fill the screen.
use crate::{
    ecs::Transform,
    renderer::{
        camera,
        visibility::{Bounds, Frustum},
    },
};
use glam::{Mat3, Mat4, Quat, Vec2, Vec3};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plane {
    anchor: Vec3,
    right: Vec3,
    up: Vec3,
    normal: Vec3,
}

impl Plane {
    pub fn matches(self, other: Self) -> bool {
        self.normal.dot(other.normal) > 0.999_995
            && self.normal.dot(self.anchor - other.anchor).abs() < 0.004
    }
    fn uv(self, point: Vec3) -> Vec2 {
        let v = point - self.anchor;
        Vec2::new(self.right.dot(v), self.up.dot(v))
    }
    fn point(self, uv: Vec2) -> Vec3 {
        self.anchor + uv.x * self.right + uv.y * self.up
    }
    fn camera(self, center: Vec2) -> Transform {
        Transform {
            position: self.point(center).to_array(),
            rotation: Quat::from_mat3(&Mat3::from_cols(self.right, self.up, self.normal))
                .normalize()
                .to_array(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pane {
    pub id: u32,
    pub plane: Plane,
    pub coverage: f32,
    pub distance: f32,
    min: Vec2,
    max: Vec2,
}

impl Pane {
    /// The shortest local dimension is the glass thickness. A mesh can be
    /// offset from its pivot, reflected, scaled, rotated or seen from behind.
    pub fn visible(
        id: u32,
        bounds: Bounds,
        pose: &Transform,
        eye: Vec3,
        vp: Mat4,
        frustum: &Frustum,
        reach: f32,
    ) -> Option<Self> {
        let q = Quat::from_array(pose.rotation);
        if !q.is_normalized() {
            return None;
        }
        let scale = Vec3::from_array(pose.scale);
        let anchor = Vec3::from_array(pose.position) + q * (Vec3::from(bounds.center) * scale);
        let extent = Vec3::from(bounds.radius) * scale.abs();
        let k = if extent.z <= extent.x.min(extent.y) {
            2
        } else if extent.x < extent.y {
            0
        } else {
            1
        };
        let i = (k + 1) % 3;
        let j = (k + 2) % 3;
        let half = Vec2::new(extent[i], extent[j]);
        if !anchor.is_finite()
            || !half.is_finite()
            || half.min_element() <= 0.001
            || extent[k] > 0.05 * half.min_element()
        {
            return None;
        }
        let [right, up, normal] = [i, j, k].map(|a| q * Vec3::AXES[a]);
        let signed = normal.dot(eye - anchor);
        if !(signed.abs() > 0.002 && signed.abs() < reach) {
            return None;
        }
        let side = signed.signum();
        let plane = Plane {
            anchor,
            right: right * side,
            up,
            normal: normal * side,
        };
        let nearest = plane.uv(eye).clamp(-half, half);
        let distance = eye.distance(plane.point(nearest));
        if distance >= reach {
            return None;
        }

        let mut polygon = [Vec3::ZERO; 12];
        let mut n = 4;
        for (i, p) in [
            Vec2::new(-1., -1.),
            Vec2::new(1., -1.),
            Vec2::ONE,
            Vec2::new(-1., 1.),
        ]
        .into_iter()
        .enumerate()
        {
            polygon[i] = plane.point(half * p);
        }
        // A convex quad clipped by six half-spaces has at most ten sides.
        for clip in frustum.0 {
            let input = polygon;
            let mut a = input[n - 1];
            let mut da = clip.dot(a.extend(1.));
            let count = n;
            n = 0;
            for &b in &input[..count] {
                let db = clip.dot(b.extend(1.));
                if (da >= 0.) != (db >= 0.) {
                    polygon[n] = a.lerp(b, da / (da - db));
                    n += 1;
                }
                if db >= 0. {
                    polygon[n] = b;
                    n += 1;
                }
                a = b;
                da = db;
            }
            if n < 3 {
                return None;
            }
        }

        let mut min = Vec2::splat(f32::INFINITY);
        let mut max = -min;
        let mut area = 0.;
        let mut prev = vp.project_point3(polygon[n - 1]).truncate();
        for &p in &polygon[..n] {
            let local = plane.uv(p);
            min = min.min(local);
            max = max.max(local);
            let current = vp.project_point3(p).truncate();
            area += prev.perp_dot(current);
            prev = current;
        }
        let coverage = area.abs() * 0.125;
        (coverage.is_finite() && coverage >= 0.001 && (max - min).min_element() > 0.0001).then_some(
            Self {
                id,
                plane,
                coverage: coverage.min(1.),
                distance,
                min,
                max,
            },
        )
    }
}

#[derive(Debug)]
pub(crate) struct Group {
    pub plane: Plane,
    pub members: Vec<Pane>,
    pub coverage: f32,
    pub distance: f32,
    min: Vec2,
    max: Vec2,
}

impl Group {
    pub fn insert(groups: &mut Vec<Self>, pane: Pane) {
        let plane = pane.plane;
        if let Some(g) = groups.iter_mut().find(|g| g.plane.matches(plane)) {
            for x in [pane.min.x, pane.max.x] {
                for y in [pane.min.y, pane.max.y] {
                    let p = g.plane.uv(plane.point(Vec2::new(x, y)));
                    g.min = g.min.min(p);
                    g.max = g.max.max(p);
                }
            }
            g.coverage = (g.coverage + pane.coverage).min(1.);
            g.distance = g.distance.min(pane.distance);
            g.members.push(pane);
        } else {
            groups.push(Self {
                plane,
                members: vec![pane],
                coverage: pane.coverage,
                distance: pane.distance,
                min: pane.min,
                max: pane.max,
            });
        }
    }
    pub fn aspect(&self) -> f32 {
        let extent = self.max - self.min;
        extent.x / extent.y
    }

    /// Keep a small guard band for motion, filtering and reuse between
    /// updates. The previous projection stays attached to its own pixels.
    pub fn capture(&self, eye: Vec3, range: f32) -> Option<Projection> {
        let span = (self.max - self.min) * 1.16 + Vec2::splat(0.012);
        let pose = self.plane.camera((self.min + self.max) * 0.5);
        let near = self.plane.normal.dot(eye - self.plane.anchor);
        let (vp, reflected) = camera::mirror(&pose, span.to_array(), eye, near + range)?;
        let mut apertures = Vec::new();
        // Exclude the empty gaps in a bank of separated windows.
        if self.members.len() > 1 && self.members.len() <= 12 {
            for pane in &self.members {
                let size = (pane.max - pane.min) * 1.12 + Vec2::splat(0.01);
                let pose = pane.plane.camera((pane.max + pane.min) * 0.5);
                if let Some((v, _)) = camera::mirror(&pose, size.to_array(), eye, near + range) {
                    apertures.push(Frustum::new(v));
                }
            }
        }
        Some(Projection {
            vp,
            reflected,
            frustum: Frustum::new(vp),
            apertures,
            eye,
            range,
        })
    }

    pub fn covered_by(&self, vp: Mat4) -> bool {
        let a = vp.project_point3(self.plane.point(self.min));
        let b = vp.project_point3(self.plane.point(self.max));
        (a.abs().max(b.abs())).truncate().max_element() < 0.985
    }
}

pub(crate) struct Projection {
    pub vp: Mat4,
    pub reflected: Vec3,
    pub frustum: Frustum,
    apertures: Vec<Frustum>,
    pub eye: Vec3,
    pub range: f32,
}

impl Projection {
    /// Exact distance to the nearest point of the world box. Large pieces
    /// of architecture can overlap the range even if their origin is far away.
    pub fn distance(&self, bounds: Bounds) -> Option<f32> {
        let delta = ((self.eye - Vec3::from(bounds.center)).abs() - Vec3::from(bounds.radius))
            .max(Vec3::ZERO);
        let d2 = delta.length_squared();
        (d2 <= self.range * self.range
            && self.frustum.contains(Some(bounds))
            && (self.apertures.is_empty()
                || self.apertures.iter().any(|f| f.contains(Some(bounds)))))
        .then(|| d2.sqrt())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3A;
    fn pane(id: u32, at: Vec3, eye: Vec3, yaw: f32) -> Option<Pane> {
        let b = Bounds {
            center: Vec3A::new(0., 1.5, 0.),
            radius: Vec3A::new(1., 1.5, 0.),
        };
        let pose = Transform {
            position: (at - 1.5 * Vec3::Y).to_array(),
            rotation: Quat::from_rotation_y(yaw).to_array(),
            ..Default::default()
        };
        let dir = if eye.z < 0. { Vec3::Z } else { Vec3::NEG_Z };
        let vp = Mat4::perspective_rh(1.1, 1.6, 0.05, 100.) * Mat4::look_to_rh(eye, dir, Vec3::Y);
        Pane::visible(id, b, &pose, eye, vp, &Frustum::new(vp), 3.)
    }
    #[test]
    fn clipped_aperture_survives_near_eye_and_respects_finite_extent() {
        let eye = Vec3::new(0., 0., 0.17);
        let a = pane(1, Vec3::ZERO, eye, 0.).expect("encloses viewport");
        assert!((a.coverage - 1.).abs() < 0.0001 && a.max.x < 0.25 && a.max.y < 0.2);
        assert!(pane(2, Vec3::Z, eye, 0.).is_none());
        assert!(pane(3, 10. * Vec3::X, eye, 0.).is_none());
        assert!(pane(4, Vec3::ZERO, 3.01 * Vec3::Z, 0.).is_none());
        assert!(pane(5, Vec3::ZERO, Vec3::ZERO, 0.).is_none());
        assert!(pane(6, Vec3::ZERO, -eye, 0.).is_some());
        assert!(pane(7, Vec3::new(2.4, 0., 0.), Vec3::Z * 2.9, 0.).is_none());
    }
    #[test]
    fn coplanar_panes_share_one_camera_but_not_the_gaps() {
        let eye = Vec3::new(0., 0., 2.);
        let mut groups = Vec::new();
        for (id, x, z, angle) in [
            (0, -1.45, 0., 0.),
            (1, 1.45, 0., std::f32::consts::PI),
            (2, 0., 0.2, 0.),
            (3, 0., 0., 0.7),
        ] {
            let pane = pane(id, Vec3::new(x, 0., z), eye, angle).expect("on screen");
            Group::insert(&mut groups, pane);
        }
        assert_eq!(groups.len(), 3);
        let g = &groups[0];
        let p = g.capture(eye, 10.).expect("valid projection");
        assert_eq!(p.reflected, -eye);
        assert!(g.covered_by(p.vp));
        let point = |x, z| Bounds {
            center: Vec3A::new(x, 0., z),
            radius: Vec3A::splat(0.02),
        };
        assert!(p.distance(point(1.6, 1.)).is_some());
        assert!(p.distance(point(0., 1.)).is_none());
        assert!(p.distance(point(1., -0.1)).is_none());
        assert!(p.distance(point(6., 9.)).is_some());
        assert!(p.distance(point(8., 9.)).is_none());
        assert!(p.vp.project_point3(Vec3::X).x < p.vp.project_point3(-Vec3::X).x);
    }
}
