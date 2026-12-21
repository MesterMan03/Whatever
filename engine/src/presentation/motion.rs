use crate::ecs::{EntityId, Transform, World};
use std::{collections::HashMap, sync::Arc};
use web_time::{Duration, Instant};

#[derive(Clone)]
struct Pose {
    id: EntityId,
    parent: Option<EntityId>,
    active: bool,
    transform: Transform,
}
impl Pose {
    fn continuous(&self, other: &Pose) -> bool {
        self.id == other.id && self.parent == other.parent && self.active == other.active
    }
}
// Most scenes have a transform per live slot. Index those directly on the
// worker, keeping a sparse fallback for worlds with a large allocator high-water mark.
enum Poses {
    Dense(Vec<Option<Pose>>),
    Sparse(HashMap<u32, Pose>),
}
impl Poses {
    fn new(world: &World) -> Self {
        let slots = world.allocator.len();
        let count = world.transforms.len();
        if slots <= count.saturating_mul(2) {
            Self::Dense(vec![None; slots])
        } else {
            Self::Sparse(HashMap::with_capacity(count))
        }
    }

    fn insert(&mut self, index: u32, pose: Pose) {
        match self {
            Self::Dense(rows) => rows[index as usize] = Some(pose),
            Self::Sparse(rows) => {
                rows.insert(index, pose);
            }
        }
    }

    fn get(&self, index: &u32) -> Option<&Pose> {
        match self {
            Self::Dense(rows) => rows.get(*index as usize)?.as_ref(),
            Self::Sparse(rows) => rows.get(index),
        }
    }
}
impl std::ops::Index<&u32> for Poses {
    type Output = Pose;
    fn index(&self, index: &u32) -> &Pose {
        self.get(index).expect("moving row in adjacent samples")
    }
}

struct Sample {
    at: Instant,
    poses: Poses,
    moving: Vec<u32>,
    camera: Option<EntityId>,
}

// A sample sees one immutable hierarchy. Resolve a shared ancestor once,
// including parents without a Transform. Only live generations may hit the cache.
struct Activity {
    states: Vec<Option<bool>>,
    path: Vec<usize>,
}

impl Activity {
    fn new(world: &World) -> Self {
        let slots = world.allocator.len();
        // Avoid allocating by the high-water mark of a mostly empty scene.
        let dense = slots <= world.transforms.len().saturating_mul(16);
        Self {
            states: if dense { vec![None; slots] } else { Vec::new() },
            path: Vec::new(),
        }
    }

    fn active(&mut self, world: &World, mut id: EntityId) -> bool {
        if self.states.is_empty() {
            return world.is_active(&id);
        }
        let active = loop {
            if !world.is_alive(&id) {
                break false;
            }
            let index = id.index as usize;
            if let Some(value) = self.states[index] {
                break value;
            }
            // A cycle closes on a provisional false entry.
            self.states[index] = Some(false);
            self.path.push(index);
            if world.disabled.contains(&id.index) {
                break false;
            }
            let Some(parent) = world.parents.get(&id.index) else {
                break true;
            };
            id = *parent;
        };
        for index in self.path.drain(..) {
            self.states[index] = Some(active);
        }
        active
    }
}

#[derive(Clone, Copy)]
struct Schedule {
    deadline: Instant,
    step: Duration,
    phase: Duration,
}

/// Render-only local poses. A third publication lets an early tick arrive
/// without interrupting the transition already on screen.
#[derive(Clone, Default)]
pub struct MotionHistory {
    older: Option<Arc<Sample>>,
    previous: Option<Arc<Sample>>,
    current: Option<Arc<Sample>>,
    schedule: Option<Schedule>,
}
impl MotionHistory {
    /// Explicit timestamps for callers without a fixed-rate clock.
    pub fn capture(&mut self, world: &World, camera: Option<EntityId>, at: Instant) {
        if self.schedule.take().is_some() {
            *self = Self::default();
        }
        self.push(world, camera, at);
    }

    /// Interpolate in simulation time. Using the last two completion times as
    /// the tick period turns fluctuations in work into changing camera speed.
    /// Track a little headroom for publication, adjusting it slowly enough
    /// that a single expensive callback cannot double the next frame's speed.
    pub fn capture_fixed(
        &mut self,
        world: &World,
        camera: Option<EntityId>,
        deadline: Instant,
        step: Duration,
        ready: Instant,
    ) {
        if step.is_zero() || ready < deadline {
            *self = Self::default();
            self.capture(world, camera, ready);
            return;
        }
        let cost = ready.saturating_duration_since(deadline);
        let margin = (step / 8).min(Duration::from_millis(2));
        let target = cost.saturating_add(margin).min(step);
        let continuous = self
            .schedule
            .filter(|s| s.step == step && s.deadline.checked_add(step) == Some(deadline));
        let phase = if let Some(s) = continuous {
            // Hold the schedule steady for normal noise in the worker.
            // Only slew the presentation clock when the budget drifts.
            let tolerance = margin / 3;
            if s.phase.saturating_add(tolerance) < target {
                s.phase + (target - s.phase).min(step / 64)
            } else if target.saturating_add(tolerance) < s.phase {
                s.phase - (s.phase - target).min(step / 256)
            } else {
                s.phase
            }
        } else {
            // New tick rate, resume or a dropped backlog. Never interpolate
            // through the time during which simulation did not run.
            *self = Self::default();
            target
        };
        let Some(at) = deadline
            .checked_add(step)
            .and_then(|at| at.checked_add(phase))
        else {
            self.capture(world, camera, ready);
            return;
        };
        self.schedule = Some(Schedule {
            deadline,
            step,
            phase,
        });
        self.push(world, camera, at);
    }

    fn push(&mut self, world: &World, camera: Option<EntityId>, at: Instant) {
        self.older = self.previous.take();
        self.previous = self.current.take();
        if self.previous.as_ref().is_some_and(|s| s.camera != camera) {
            self.previous = None;
            self.older = None;
        }
        // Detect moving rows once on the worker, not once per display frame.
        // Changes to a parent need no duplicate work for stationary children.
        let mut moving = Vec::new();
        let mut poses = Poses::new(world);
        let mut activity = Activity::new(world);
        for (&idx, t) in &world.transforms {
            // Omit both endpoints, so a change of mode also breaks continuity
            // when a late fixed update would otherwise reach into an older pair.
            if !world.latest_poses.is_empty() && world.latest_poses.contains(&idx) {
                continue;
            }
            let Some(id) = world.allocator.live_id(idx) else {
                continue;
            };
            let pose = Pose {
                id,
                parent: world.parents.get(&idx).copied(),
                active: activity.active(world, id),
                transform: t.clone(),
            };
            if let Some(from) = self.previous.as_ref().and_then(|s| s.poses.get(&idx))
                && from.continuous(&pose)
                && from.transform != *t
            {
                moving.push(idx);
            }
            poses.insert(idx, pose);
        }
        self.current = Some(Arc::new(Sample {
            at,
            poses,
            moving,
            camera,
        }));
    }

    /// Last time a submitted pose can still be interpolating. A renderer
    /// that skips ticks must apply the endpoint once before it drops a row.
    pub fn settled_at(&self) -> Option<Instant> {
        let current = self.current.as_ref()?;
        let previous = self.previous.as_ref()?;
        if self.schedule.is_some() {
            Some(current.at)
        } else {
            current
                .at
                .checked_add(current.at.saturating_duration_since(previous.at))
        }
    }

    pub fn sample(&self, world: &World, now: Instant) -> HashMap<u32, Transform> {
        let mut result = world.transforms.clone();
        self.interpolate(now, |index, transform| {
            result.insert(index, transform);
        });
        result
    }

    /// Apply just the moving rows to a private presentation world. A fixed
    /// clock can touch one row twice, so restore in reverse order.
    pub fn with_sample<R>(
        &self,
        world: &mut World,
        now: Instant,
        undo: &mut Vec<(u32, Transform)>,
        render: impl FnOnce(&World) -> R,
    ) -> R {
        undo.clear();
        self.interpolate(now, |index, transform| {
            if let Some(row) = world.transforms.get_mut(&index) {
                undo.push((index, std::mem::replace(row, transform)));
            }
        });
        let result = render(world);
        for (index, transform) in undo.drain(..).rev() {
            if let Some(row) = world.transforms.get_mut(&index) {
                *row = transform;
            }
        }
        result
    }

    fn interpolate(&self, now: Instant, mut set: impl FnMut(u32, Transform)) {
        let (Some(previous), Some(current)) = (&self.previous, &self.current) else {
            return;
        };
        let fixed = self.schedule.is_some();
        let (start, end) = if fixed && now < previous.at {
            for i in &current.moving {
                set(*i, previous.poses[i].transform.clone());
            }
            let Some(older) = self.older.as_ref() else {
                return;
            };
            (older, previous)
        } else {
            (previous, current)
        };
        let duration = end.at.saturating_duration_since(start.at).as_secs_f32();
        if duration <= 0. {
            return;
        }
        let origin = if fixed { start.at } else { end.at };
        let alpha = (now.saturating_duration_since(origin).as_secs_f32() / duration).clamp(0., 1.);
        if alpha >= 1. {
            return;
        }
        for &index in &end.moving {
            let from = &start.poses[&index];
            let to = &end.poses[&index];
            if !Arc::ptr_eq(end, current)
                && !current.poses.get(&index).is_some_and(|p| p.continuous(to))
            {
                continue;
            }
            let rotation = |value: [f32; 4]| {
                let q = glam::Quat::from_array(value);
                if q.is_finite() && q.length_squared() > 1e-10 {
                    q.normalize()
                } else {
                    glam::Quat::IDENTITY
                }
            };
            set(
                index,
                Transform {
                    position: glam::Vec3::from(from.transform.position)
                        .lerp(to.transform.position.into(), alpha)
                        .to_array(),
                    rotation: rotation(from.transform.rotation)
                        .slerp(rotation(to.transform.rotation), alpha)
                        .to_array(),
                    scale: glam::Vec3::from(from.transform.scale)
                        .lerp(to.transform.scale.into(), alpha)
                        .to_array(),
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    #[test]
    fn sampling_in_place_matches_full_sample_and_restores_authoritative_poses() {
        let mut world = World::new();
        let id = world.create_entity();
        let mut history = MotionHistory::default();
        let at = Instant::now();
        let step = Duration::from_millis(16);
        let mut undo = Vec::new();
        for tick in 0..6 {
            if tick == 3 {
                for _ in 0..42 {
                    world.create_entity();
                }
            }
            world.transforms.insert(
                id.index,
                Transform {
                    position: [tick as f32, 0., 0.],
                    ..Default::default()
                },
            );
            let deadline = at + step * tick;
            history.capture_fixed(&world, None, deadline, step, deadline + step / 4);
            let before = world.transforms.clone();
            for delay in [4, 8, 12, 24] {
                let now = deadline + Duration::from_millis(delay);
                let expected = history.sample(&world, now);
                history.with_sample(&mut world, now, &mut undo, |frame| {
                    assert_eq!(frame.transforms, expected);
                });
                assert!(undo.is_empty());
                assert_eq!(world.transforms, before);
            }
        }
    }

    #[test]
    fn pose_activity_handles_shared_parents_stale_ids_and_cycles() {
        let mut world = World::new();
        let root = world.create_entity();
        let parent = world.create_entity();
        let a = world.create_entity();
        let b = world.create_entity();
        world.transforms.insert(a.index, Transform::default());
        world.transforms.insert(b.index, Transform::default());
        assert!(world.set_parent(parent, Some(root)));
        assert!(world.set_parent(a, Some(parent)));
        assert!(world.set_parent(b, Some(parent)));
        let verify = |world: &World| {
            let mut activity = Activity::new(world);
            for id in [a, b, parent, root, b, a] {
                assert_eq!(activity.active(world, id), world.is_active(&id));
            }
        };
        verify(&world);
        world.set_enabled(&root, false);
        verify(&world);
        world.set_enabled(&root, true);
        world.parents.insert(
            b.index,
            EntityId {
                generation: 1,
                ..parent
            },
        );
        verify(&world);
        world.parents.insert(root.index, parent);
        verify(&world);
    }

    #[test]
    fn frames_interpolate_local_hierarchies_and_stop_at_latest_pose() {
        let mut world = World::new();
        let rig = world.create_entity();
        let camera = world.create_entity();
        world.transforms.insert(rig.index, Transform::default());
        world.transforms.insert(
            camera.index,
            Transform {
                position: [0.0, 0.0, 2.0],
                ..Default::default()
            },
        );
        assert!(world.set_parent(camera, Some(rig)));
        let mut history = MotionHistory::default();
        let at = Instant::now();
        history.capture(&world, Some(camera), at);
        world.transforms.get_mut(&rig.index).expect("rig").position = [10.0, 0.0, 0.0];
        world.transforms.get_mut(&rig.index).expect("rig").rotation =
            glam::Quat::from_rotation_y(std::f32::consts::PI / 2.0).to_array();
        history.capture(&world, Some(camera), at + Duration::from_millis(20));
        assert_eq!(history.settled_at(), Some(at + Duration::from_millis(40)));
        let sampled = history.sample(&world, at + Duration::from_millis(30));
        assert!((sampled[&rig.index].position[0] - 5.0).abs() < 1e-5);
        let mut rendered = world.clone();
        rendered.transforms = sampled;
        let pose = rendered.world_transform(&camera).expect("pose");
        assert!((pose.position[0] - (5.0 + 2.0_f32.sqrt())).abs() < 1e-4);
        assert_eq!(world.transforms[&rig.index].position[0], 10.0);
        assert_eq!(
            history.sample(&world, at + Duration::from_secs(2))[&rig.index].position[0],
            10.0
        );
    }
    #[test]
    fn latest_pose_tracks_custom_buffers_without_disabling_other_interpolation() {
        let mut world = World::new();
        let camera = world.create_entity();
        let actor = world.create_entity();
        let mut motion = MotionHistory::default();
        let start = Instant::now();
        for n in 0..=4 {
            if n == 1 {
                world.latest_poses.insert(camera.index);
            }
            if n == 3 {
                world.latest_poses.remove(&camera.index);
            }
            for id in [camera, actor] {
                world.transforms.insert(
                    id.index,
                    Transform {
                        position: [n as f32, 0., 0.],
                        ..Default::default()
                    },
                );
            }
            let now = start + Duration::from_millis(n * 20);
            motion.capture(&world, Some(camera), now);
            if n == 0 {
                continue;
            }
            let sampled = motion.sample(&world, now + Duration::from_millis(10));
            assert_eq!(sampled[&actor.index].position[0], n as f32 - 0.5);
            assert_eq!(
                sampled[&camera.index].position[0],
                if n == 4 { 3.5 } else { n as f32 }
            );
        }
        world.latest_poses.insert(camera.index);
        world.destroy_entity(camera);
        assert!(world.latest_poses.is_empty());
    }
    #[test]
    fn a_slow_renderer_still_receives_adjacent_tick_poses() {
        let mut world = World::new();
        let id = world.create_entity();
        let mut history = MotionHistory::default();
        let at = Instant::now();
        for n in 0..=4 {
            world.transforms.insert(
                id.index,
                Transform {
                    position: [n as f32, 0.0, 0.0],
                    ..Default::default()
                },
            );
            history.capture(&world, None, at + Duration::from_millis(n * 10));
        }
        let rendered = history.sample(&world, at + Duration::from_millis(45));
        assert!((rendered[&id.index].position[0] - 3.5).abs() < 1e-5);
    }
    #[test]
    fn new_generations_reparenting_and_camera_cuts_are_immediate() {
        let mut w = World::new();
        let old = w.create_entity();
        w.transforms.insert(old.index, Transform::default());
        let mut history = MotionHistory::default();
        let at = Instant::now();
        history.capture(&w, None, at);
        w.destroy_entity(old);
        let new = w.create_entity();
        w.transforms.insert(
            new.index,
            Transform {
                position: [50.0, 0.0, 0.0],
                ..Default::default()
            },
        );
        history.capture(&w, None, at + Duration::from_millis(20));
        assert_eq!(
            history.sample(&w, at + Duration::from_millis(21))[&new.index].position[0],
            50.0
        );
        let parent = w.create_entity();
        assert!(w.set_parent(new, Some(parent)));
        w.transforms.get_mut(&new.index).expect("pose").position[0] = 80.0;
        history.capture(&w, None, at + Duration::from_millis(40));
        assert_eq!(
            history.sample(&w, at + Duration::from_millis(41))[&new.index].position[0],
            80.0
        );
        w.transforms.get_mut(&new.index).expect("pose").position[0] = 100.0;
        history.capture(&w, Some(new), at + Duration::from_millis(60));
        assert_eq!(
            history.sample(&w, at + Duration::from_millis(61))[&new.index].position[0],
            100.0
        );
    }
    #[test]
    fn normal_publication_variation_preserves_exact_tick_spacing() {
        let world = World::new();
        let mut history = MotionHistory::default();
        let start = Instant::now();
        let step = Duration::from_millis(16);
        for (tick, cost_us) in [6000, 6440, 5460, 6520, 5550].into_iter().enumerate() {
            let deadline = start + step * tick as u32;
            history.capture_fixed(
                &world,
                None,
                deadline,
                step,
                deadline + Duration::from_micros(cost_us),
            );
            assert_eq!(
                history.current.as_ref().expect("frame").at,
                deadline + step + Duration::from_millis(8)
            );
        }
    }

    #[test]
    fn fixed_updates_handle_early_and_late_publications_without_a_change_in_speed() {
        let mut world = World::new();
        let id = world.create_entity();
        let start = Instant::now();
        let mut history = MotionHistory::default();
        let step = Duration::from_millis(16);
        let mut last = None;
        let mut tick = 0;
        // A 1 kHz display makes the discontinuities easy to see. These
        // varying callback times all fit comfortably within one tick.
        for ms in 0..800 {
            let now = start + Duration::from_millis(ms);
            let delay = [6, 5, 7, 5, 6, 7, 4][(tick % 7) as usize];
            if ms == tick * 16 + delay {
                world.transforms.insert(
                    id.index,
                    Transform {
                        position: [tick as f32 * 16., 0., 0.],
                        ..Default::default()
                    },
                );
                history.capture_fixed(
                    &world,
                    Some(id),
                    start + Duration::from_millis(tick * 16),
                    step,
                    now,
                );
                tick += 1;
            }
            if ms > 52 {
                let x = history.sample(&world, now)[&id.index].position[0];
                if let Some(prev) = last {
                    let speed: f32 = x - prev;
                    assert!(
                        (speed - 1.).abs() < 0.03,
                        "rendered velocity {speed} at {ms} ms"
                    );
                }
                last = Some(x);
            }
        }
        assert_eq!(
            history.sample(&world, start + Duration::from_secs(2))[&id.index],
            world.transforms[&id.index]
        );
    }

    #[test]
    fn fixed_sampling_preserves_cuts_resets_and_stationary_endpoints() {
        let mut world = World::new();
        let id = world.create_entity();
        let parent = world.create_entity();
        let mut history = MotionHistory::default();
        let begin = Instant::now();
        let stamp = |ms| begin + Duration::from_millis(ms);
        let capture = |h: &mut MotionHistory, w: &mut World, ms, x| {
            w.transforms.insert(
                id.index,
                Transform {
                    position: [x, 0., 0.],
                    ..Default::default()
                },
            );
            h.capture_fixed(
                w,
                Some(id),
                stamp(ms),
                Duration::from_millis(16),
                stamp(ms + 4),
            );
        };
        capture(&mut history, &mut world, 0, 0.);
        capture(&mut history, &mut world, 16, 16.);
        capture(&mut history, &mut world, 32, 16.);
        // At time 36 the previous segment is still finishing.
        assert!((history.sample(&world, stamp(36))[&id.index].position[0] - 14.).abs() < 0.001);
        assert!(history.current.as_ref().expect("frame").moving.is_empty());
        capture(&mut history, &mut world, 48, 32.);
        assert_eq!(
            history.sample(&world, stamp(52))[&id.index].position[0],
            16.
        );
        world.set_parent(id, Some(parent));
        capture(&mut history, &mut world, 64, 100.);
        assert_eq!(
            history.sample(&world, stamp(68))[&id.index].position[0],
            100.
        );
        capture(&mut history, &mut world, 160, 300.);
        assert_eq!(
            history.sample(&world, stamp(164))[&id.index].position[0],
            300.
        );
    }
}
