//! Query the storage maps directly. Avoid deserializing or cloning a row just
//! to decide whether it participates in a join.
use super::{EntityId, Transform, World, components::*};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

trait Index {
    fn len(&self) -> usize;
    fn has(&self, index: u32) -> bool;
    fn keys(&self) -> Vec<u32>;
}
impl<T> Index for HashMap<u32, T> {
    fn len(&self) -> usize {
        HashMap::len(self)
    }
    fn has(&self, index: u32) -> bool {
        self.contains_key(&index)
    }
    fn keys(&self) -> Vec<u32> {
        self.keys().copied().collect()
    }
}

// A restored or independently edited clone must never reuse another world's stamp.
fn stamp() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
pub(crate) struct ScriptState {
    pub layout: u64,
    pub poses: u64,
    pub values: u64,
    pub dirty: HashMap<String, std::collections::HashSet<u32>>,
    pub absolute: HashMap<EntityId, Transform>,
}
impl Default for ScriptState {
    fn default() -> Self {
        Self {
            layout: stamp(),
            poses: stamp(),
            values: stamp(),
            dirty: HashMap::new(),
            absolute: HashMap::new(),
        }
    }
}
impl Clone for ScriptState {
    fn clone(&self) -> Self {
        Self {
            layout: self.layout,
            poses: self.poses,
            values: self.values,
            dirty: HashMap::new(),
            absolute: HashMap::new(),
        }
    }
}
impl ScriptState {
    pub fn structure(&mut self) {
        self.layout = stamp();
    }
    pub fn field(&mut self, kind: &str, index: u32) {
        self.values = stamp();
        if let Some(changes) = self.dirty.get_mut(kind) {
            changes.insert(index);
        }
    }
    pub fn moved(&mut self) {
        self.poses = stamp();
    }
}
impl World {
    fn index_for(&self, kind: &str) -> Option<&dyn Index> {
        Some(match kind {
            COMPONENT_TRANSFORM => &self.transforms,
            COMPONENT_RIGID_BODY_STATE => &self.rigid_body_states,
            COMPONENT_SPRITE_RENDERER => &self.sprite_renderers,
            COMPONENT_TEXT_RENDERER => &self.text_renderers,
            COMPONENT_CAMERA => &self.camera_components,
            COMPONENT_MESH_RENDERER => &*self.mesh_renderers,
            COMPONENT_AMBIENT_LIGHT => &self.ambient_lights,
            COMPONENT_DIRECTIONAL_LIGHT => &self.directional_lights,
            COMPONENT_POINT_LIGHT => &self.point_lights,
            COMPONENT_SPOT_LIGHT => &self.spot_lights,
            COMPONENT_LIGHT_VOLUME => &self.light_volumes,
            COMPONENT_SCREEN_PANEL => &self.screen_panels,
            _ => self.custom.get(kind)?.as_ref(),
        })
    }

    pub(crate) fn has_stored_component(&self, index: u32, kind: &str) -> bool {
        matches!(kind, "core:entity" | "core:world_transform")
            || self.index_for(kind).is_some_and(|store| store.has(index))
    }

    pub fn query_ids(&self, kinds: &[&str]) -> Vec<EntityId> {
        if kinds.is_empty() {
            return Vec::new();
        }
        let mut indexes = Vec::with_capacity(kinds.len());
        for &kind in kinds {
            if matches!(kind, "core:entity" | "core:world_transform") {
                continue;
            }
            let Some(store) = self.index_for(kind) else {
                return Vec::new();
            };
            indexes.push(store);
        }
        indexes.sort_unstable_by_key(|s| s.len());
        let Some((small, rest)) = indexes.split_first() else {
            return self
                .allocator
                .alive_entity_ids()
                .filter(|id| self.is_active(id))
                .collect();
        };
        let mut keys = small.keys();
        keys.sort_unstable();
        keys.into_iter()
            .filter(|idx| rest.iter().all(|other| other.has(*idx)))
            .filter_map(|idx| self.allocator.live_id(idx))
            .filter(|id| self.is_active(id))
            .collect()
    }

    pub(crate) fn script_world_pose(&mut self, id: EntityId) -> Option<Transform> {
        if !self.is_alive(&id) {
            return None;
        }
        if let Some(pose) = self.script_state.absolute.get(&id) {
            return Some(pose.clone());
        }
        let pose = self.world_transform(&id)?;
        self.script_state.absolute.insert(id, pose.clone());
        Some(pose)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn joins_are_sorted_and_skip_inactive_entities() {
        let mut w = World::new();
        w.allow_missing_components_for_editor();
        let parent = w.create_entity();
        let a = w.create_entity();
        let b = w.create_entity();
        for id in [b, a] {
            assert!(w.set_component(&id, "demo:script", json!({})));
            assert!(w.set_component(&id, COMPONENT_TRANSFORM, json!(Transform::default())));
        }
        let kinds = ["core:entity", "demo:script", COMPONENT_TRANSFORM];
        assert_eq!(w.query_ids(&kinds), [a, b]);
        assert!(w.query_ids(&[]).is_empty());
        assert!(w.query_ids(&["demo:absent"]).is_empty());
        assert!(w.set_parent(b, Some(parent)));
        assert!(w.set_enabled(&parent, false));
        assert_eq!(w.query_ids(&kinds), [a]);
        assert!(w.destroy_entity(a));
        let next = w.create_entity();
        assert_ne!(next, a);
        assert!(w.query_ids(&kinds).is_empty());
    }
    #[test]
    fn cached_poses_follow_parent_edits_even_without_a_scene_journal() {
        let mut w = World::new();
        w.skip_scene_journal = true;
        let a = w.create_entity();
        let b = w.create_entity();
        w.set_parent(b, Some(a));
        assert_eq!(w.script_world_pose(b).expect("pose").position, [0.; 3]);
        let pose = Transform {
            position: [3., 4., 5.],
            ..Default::default()
        };
        assert!(w.set_component(&a, COMPONENT_TRANSFORM, json!(pose)));
        assert_eq!(
            w.script_world_pose(b).expect("pose").position,
            pose.position
        );
        w.set_parent(b, None);
        assert_eq!(w.script_world_pose(b).expect("pose").position, [0.; 3]);
        w.destroy_entity(b);
        assert!(w.script_world_pose(b).is_none());
    }
}
