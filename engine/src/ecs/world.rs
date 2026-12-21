use super::components::{
    AmbientLight, COMPONENT_AMBIENT_LIGHT, COMPONENT_CAMERA, COMPONENT_DIRECTIONAL_LIGHT,
    COMPONENT_LIGHT_VOLUME, COMPONENT_MESH_RENDERER, COMPONENT_POINT_LIGHT, COMPONENT_SPOT_LIGHT,
    COMPONENT_SPRITE_RENDERER, COMPONENT_TEXT_RENDERER, COMPONENT_TRANSFORM, CameraComponent,
    DirectionalLight, LightVolume, MeshRenderer, PointLight, SpotLight, SpriteRenderer,
    TextRenderer, Transform,
};
use super::components::{COMPONENT_SCREEN_PANEL, ScreenPanel};
use super::entity::{EntityAllocator, EntityId};
use glam::{Quat, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

impl Transform {
    /// Compose parent-first, matching the engine's component-wise scale
    /// convention even for rotated children of non-uniformly scaled nodes.
    #[inline]
    pub(crate) fn child_pose(&self, local: &Self) -> Self {
        let rotation = Quat::from_array(self.rotation);
        let scale = Vec3::from(self.scale);
        Self {
            position: (Vec3::from(self.position) + rotation * (scale * Vec3::from(local.position)))
                .to_array(),
            rotation: (rotation * Quat::from_array(local.rotation))
                .normalize()
                .to_array(),
            scale: (scale * Vec3::from(local.scale)).to_array(),
        }
    }
}

/// These rows contain paths, labels or lists that rarely change between
/// ticks. Share the table across published worlds until a writer edits it.
/// The wire format remains a map, and mutable access never aliases a reader.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SharedRows<T>(Arc<HashMap<u32, T>>);
impl<T> Default for SharedRows<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}
impl<T> std::ops::Deref for SharedRows<T> {
    type Target = HashMap<u32, T>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl<T: Clone> std::ops::DerefMut for SharedRows<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}
impl<'a, T> IntoIterator for &'a SharedRows<T> {
    type Item = (&'a u32, &'a T);
    type IntoIter = std::collections::hash_map::Iter<'a, u32, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct World {
    #[serde(skip)]
    pub(crate) graphics: crate::renderer::graphics::Graphics,
    #[serde(skip)]
    pub(crate) script_state: super::query::ScriptState,
    #[serde(skip)]
    pub(crate) scene_changes: super::snapshot::SceneChanges,
    #[serde(skip)]
    pub(crate) skip_scene_journal: bool,
    #[serde(default)]
    pub names: SharedRows<String>,
    #[serde(default)]
    pub tags: SharedRows<Vec<String>>,
    #[serde(default)]
    pub component_types: std::collections::BTreeMap<String, super::ComponentDefinition>,
    #[serde(default)]
    pub component_instances: HashMap<String, HashMap<u32, u64>>,
    #[serde(default)]
    next_component_instance: u64,
    #[serde(skip)]
    pub(crate) allow_missing_components: bool,
    #[serde(default)]
    pub root_order: Vec<EntityId>,
    pub disabled: std::collections::HashSet<u32>,
    pub rigid_body_states: HashMap<u32, super::RigidBodyState>,
    pub allocator: EntityAllocator,
    /// Local transforms synchronized with script-owned per-tick render buffers.
    #[serde(skip)]
    pub(crate) latest_poses: std::collections::HashSet<u32>,
    pub transforms: HashMap<u32, Transform>,
    pub sprite_renderers: HashMap<u32, SpriteRenderer>,
    pub text_renderers: HashMap<u32, TextRenderer>,
    #[serde(default)]
    pub screen_panels: HashMap<u32, ScreenPanel>,
    pub camera_components: HashMap<u32, CameraComponent>,
    pub mesh_renderers: SharedRows<MeshRenderer>,
    pub ambient_lights: HashMap<u32, AmbientLight>,
    pub directional_lights: HashMap<u32, DirectionalLight>,
    pub point_lights: HashMap<u32, PointLight>,
    #[serde(default)]
    pub spot_lights: HashMap<u32, SpotLight>,
    #[serde(default)]
    pub light_volumes: HashMap<u32, LightVolume>,
    /// Copy-on-write by type and row. A change to one detailed collider or
    /// scripted component must not deep-clone every row still being rendered.
    pub custom: HashMap<String, Arc<HashMap<u32, Arc<serde_json::Value>>>>,
    /// child index → parent `EntityId`
    pub parents: HashMap<u32, EntityId>,
    /// parent index → child indices
    pub children: SharedRows<Vec<u32>>,
}

impl World {
    // Phone presentation and Studio's snapshot comparison only need render
    // data and hierarchy. Avoid copying definitions, handles and physics state.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn render_snapshot(&self) -> World {
        World {
            graphics: self.graphics.clone(),
            allocator: self.allocator.clone(),
            disabled: self.disabled.clone(),
            parents: self.parents.clone(),
            children: self.children.clone(),
            names: self.names.clone(),
            latest_poses: self.latest_poses.clone(),
            transforms: self.transforms.clone(),
            sprite_renderers: self.sprite_renderers.clone(),
            text_renderers: self.text_renderers.clone(),
            screen_panels: self.screen_panels.clone(),
            camera_components: self.camera_components.clone(),
            mesh_renderers: self.mesh_renderers.clone(),
            ambient_lights: self.ambient_lights.clone(),
            directional_lights: self.directional_lights.clone(),
            point_lights: self.point_lights.clone(),
            spot_lights: self.spot_lights.clone(),
            light_volumes: self.light_volumes.clone(),
            ..World::new()
        }
    }

    pub fn new() -> Self {
        World {
            graphics: Default::default(),
            script_state: Default::default(),
            scene_changes: Default::default(),
            skip_scene_journal: false,
            names: SharedRows::default(),
            tags: SharedRows::default(),
            component_types: Default::default(),
            component_instances: Default::default(),
            next_component_instance: 0,
            allow_missing_components: false,
            root_order: Vec::new(),
            disabled: Default::default(),
            rigid_body_states: HashMap::new(),
            allocator: EntityAllocator::new(),
            latest_poses: Default::default(),
            transforms: HashMap::new(),
            sprite_renderers: HashMap::new(),
            text_renderers: HashMap::new(),
            screen_panels: HashMap::new(),
            camera_components: HashMap::new(),
            mesh_renderers: SharedRows::default(),
            ambient_lights: HashMap::new(),
            directional_lights: HashMap::new(),
            point_lights: HashMap::new(),
            spot_lights: HashMap::new(),
            light_volumes: HashMap::new(),
            custom: HashMap::new(),
            parents: HashMap::new(),
            children: SharedRows::default(),
        }
    }

    pub fn create_entity(&mut self) -> EntityId {
        self.script_state.structure();
        let id = self.allocator.alloc();
        self.root_order.push(id);
        if !self.skip_scene_journal {
            self.scene_changes.created.insert(id);
        }
        id
    }

    /// Set (or clear) the parent of `child_id`.
    ///
    /// - Pass `Some(parent_id)` to attach; pass `None` to detach.
    /// - Returns `false` if either entity is stale or if the operation would
    ///   create a cycle (parent is a descendant of child).
    pub fn set_parent(&mut self, child_id: EntityId, parent_id: Option<EntityId>) -> bool {
        if !self.allocator.is_alive(&child_id) {
            tracing::warn!(entity_id = %child_id, "set_parent: child entity is stale");
            return false;
        }

        if let Some(parent) = parent_id {
            if !self.allocator.is_alive(&parent) || parent == child_id {
                return false;
            }
            let mut cursor = parent;
            for _ in 0..=self.allocator.len() {
                if cursor == child_id {
                    return false;
                }
                match self.get_parent(&cursor) {
                    Some(next) => cursor = next,
                    None => break,
                }
            }
        }
        self.script_state.structure();
        self.mark_hierarchy(child_id);
        if let Some(old_parent) = self.get_parent(&child_id) {
            self.mark_metadata(old_parent);
        }
        if let Some(parent) = parent_id {
            self.mark_metadata(parent);
        }
        if let Some(old_parent) = self.parents.remove(&child_id.index)
            && let Some(siblings) = self.children.get_mut(&old_parent.index)
        {
            siblings.retain(|&idx| idx != child_id.index);
        }
        let Some(parent_id) = parent_id else {
            self.root_order.retain(|id| *id != child_id);
            self.root_order.push(child_id);
            return true;
        };

        self.root_order.retain(|id| *id != child_id);
        self.parents.insert(child_id.index, parent_id);
        self.children
            .entry(parent_id.index)
            .or_default()
            .push(child_id.index);
        true
    }

    /// Return the parent of `id`, or `None` if it has no parent or is stale.
    pub fn get_parent(&self, id: &EntityId) -> Option<EntityId> {
        if !self.allocator.is_alive(id) {
            return None;
        }
        self.parents.get(&id.index).copied()
    }

    /// Return all live children of `id`.
    pub fn get_children(&self, id: &EntityId) -> Vec<EntityId> {
        if !self.allocator.is_alive(id) {
            return Vec::new();
        }
        self.children
            .get(&id.index)
            .map(|idxs| {
                idxs.iter()
                    .filter_map(|&idx| {
                        (self.parents.get(&idx) == Some(id))
                            .then(|| self.allocator.live_id(idx))
                            .flatten()
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// A stable traversal, deduplicated when roots overlap; stale roots are ignored.
    pub fn hierarchy(&self, roots: impl IntoIterator<Item = EntityId>) -> Vec<EntityId> {
        let mut pending: Vec<_> = roots.into_iter().collect();
        pending.reverse();
        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::new();
        while let Some(id) = pending.pop() {
            if !self.is_alive(&id) || !seen.insert(id) {
                continue;
            }
            result.push(id);
            pending.extend(self.get_children(&id).into_iter().rev());
        }
        result
    }

    /// Compute the world-space `Transform` for `id` by composing all ancestor
    /// transforms.  Returns `None` if the entity is stale or has no `Transform`.
    ///
    /// Composition (TRS, parent-first):
    ///   world_pos   = parent_world_pos + parent_world_rot × (parent_world_scale * local_pos)
    ///   world_rot   = parent_world_rot * local_rot
    ///   world_scale = parent_world_scale * local_scale  (component-wise)
    pub fn world_transform(&self, id: &EntityId) -> Option<Transform> {
        if !self.allocator.is_alive(id) {
            return None;
        }

        // Most render poses have only a handful of ancestors. Keep the
        // common path on the stack, preserving full depth and TRS order.
        let mut chain = [0u32; 12];
        let mut len = 0;
        let mut overflow = Vec::new();
        let mut cursor = id.index;
        // Guard against degenerate cycles that somehow slipped through.
        for _ in 0..=self.allocator.len() {
            if len < chain.len() {
                chain[len] = cursor;
                len += 1;
            } else {
                overflow.push(cursor);
            }
            match self.parents.get(&cursor) {
                Some(parent) => cursor = parent.index,
                None => break,
            }
        }

        // Compose from root down.
        let mut pose = Transform::default();
        for &idx in overflow.iter().rev().chain(chain[..len].iter().rev()) {
            // A parent without a Transform is treated as identity.
            if let Some(local) = self.transforms.get(&idx) {
                pose = pose.child_pose(local);
            }
        }
        Some(pose)
    }

    /// Returns false if `id` is stale.
    ///
    /// All children of the destroyed entity are also destroyed recursively.
    pub fn destroy_entity(&mut self, id: EntityId) -> bool {
        if !self.allocator.is_alive(&id) {
            return false;
        }

        // Collect the full subtree (breadth-first) so we can free everything.
        let mut to_destroy: Vec<u32> = vec![id.index];
        let mut head = 0;
        while head < to_destroy.len() {
            let idx = to_destroy[head];
            head += 1;
            if let Some(kids) = self.children.get(&idx) {
                to_destroy.extend_from_slice(kids);
            }
        }

        if let Some(parent) = self.get_parent(&id) {
            self.mark_metadata(parent);
        }
        // Detach the root from its own parent.
        if let Some(old_parent) = self.parents.remove(&id.index)
            && let Some(siblings) = self.children.get_mut(&old_parent.index)
        {
            siblings.retain(|&i| i != id.index);
        }

        self.script_state.structure();
        // Free every entity in the subtree.
        for idx in to_destroy {
            let eid = self.allocator.live_id(idx);
            if let Some(eid) = eid {
                if !self.skip_scene_journal {
                    self.scene_changes.removed.insert(eid);
                }
                self.script_state.absolute.remove(&eid);
                self.disabled.remove(&idx);
                self.root_order.retain(|id| *id != eid);
                self.allocator.free(eid);
            }
            self.names.remove(&idx);
            self.tags.remove(&idx);
            self.latest_poses.remove(&idx);
            self.transforms.remove(&idx);
            self.rigid_body_states.remove(&idx);
            self.sprite_renderers.remove(&idx);
            self.text_renderers.remove(&idx);
            self.screen_panels.remove(&idx);
            self.camera_components.remove(&idx);
            self.mesh_renderers.remove(&idx);
            self.ambient_lights.remove(&idx);
            self.directional_lights.remove(&idx);
            self.point_lights.remove(&idx);
            self.spot_lights.remove(&idx);
            self.light_volumes.remove(&idx);
            for instances in self.component_instances.values_mut() {
                instances.remove(&idx);
            }
            for type_map in self.custom.values_mut() {
                if type_map.contains_key(&idx) {
                    Arc::make_mut(type_map).remove(&idx);
                }
            }
            self.children.remove(&idx);
            self.parents.remove(&idx);
        }
        true
    }

    pub fn is_alive(&self, id: &EntityId) -> bool {
        self.allocator.is_alive(id)
    }

    /// Texture producers never take over the screen just because they are
    /// listed earlier in the scene. Scripts still control explicit switches.
    pub(crate) fn opening_camera(&self) -> Option<EntityId> {
        self.allocator.alive_entity_ids().find(|id| {
            self.camera_components
                .get(&id.index)
                .is_some_and(|cam| cam.target.is_none())
                && self.is_active(id)
        })
    }

    /// Set a component on an entity. Returns false and logs a warning on failure
    /// (stale entity, or invalid JSON shape for built-in types).
    pub fn set_component(&mut self, id: &EntityId, type_id: &str, data: serde_json::Value) -> bool {
        if !self.allocator.is_alive(id) {
            tracing::warn!(entity_id = %id, type_id, "ComponentSet on stale entity");
            return false;
        }
        let data = if let Some(definition) = self.component_types.get(type_id) {
            match definition.normalize(&data) {
                Ok(data) => data,
                Err(error) => {
                    tracing::warn!(%type_id, %error, "component rejected");
                    return false;
                }
            }
        } else if !super::is_native_component(type_id) && !self.allow_missing_components {
            tracing::warn!(%type_id, "unregistered component rejected");
            return false;
        } else {
            data
        };
        self.mark_component(*id, type_id);
        if type_id == "core:transform" {
            self.mark_hierarchy(*id);
        }
        let idx = id.index;
        if !self.has_stored_component(idx, type_id) {
            self.script_state.structure();
            let Some(next) = self.next_component_instance.checked_add(1) else {
                return false;
            };
            self.next_component_instance = next;
            self.component_instances
                .entry(type_id.to_owned())
                .or_default()
                .insert(idx, next);
        }
        match type_id {
            "core:entity" | "core:world_transform" => return false,
            super::COMPONENT_RIGID_BODY_STATE => return false,
            COMPONENT_TRANSFORM => match serde_json::from_value::<Transform>(data) {
                Ok(t) => {
                    self.transforms.insert(idx, t);
                }
                Err(e) => {
                    tracing::warn!("invalid core:transform data: {e}");
                    return false;
                }
            },
            COMPONENT_SPRITE_RENDERER => match serde_json::from_value::<SpriteRenderer>(data) {
                Ok(s) => {
                    self.sprite_renderers.insert(idx, s);
                }
                Err(e) => {
                    tracing::warn!("invalid core:sprite_renderer data: {e}");
                    return false;
                }
            },
            COMPONENT_TEXT_RENDERER => match serde_json::from_value::<TextRenderer>(data) {
                Ok(t) => {
                    self.text_renderers.insert(idx, t);
                }
                Err(e) => {
                    tracing::warn!("invalid core:text_renderer data: {e}");
                    return false;
                }
            },
            COMPONENT_CAMERA => match serde_json::from_value::<CameraComponent>(data) {
                Ok(c) => {
                    self.camera_components.insert(idx, c);
                }
                Err(e) => {
                    tracing::warn!("invalid core:camera data: {e}");
                    return false;
                }
            },
            COMPONENT_MESH_RENDERER => match serde_json::from_value::<MeshRenderer>(data) {
                Ok(m) => {
                    self.mesh_renderers.insert(idx, m);
                }
                Err(e) => {
                    tracing::warn!("invalid core:mesh_renderer data: {e}");
                    return false;
                }
            },
            COMPONENT_AMBIENT_LIGHT => match serde_json::from_value::<AmbientLight>(data) {
                Ok(l) => {
                    self.ambient_lights.insert(idx, l);
                }
                Err(e) => {
                    tracing::warn!("invalid core:ambient_light data: {e}");
                    return false;
                }
            },
            COMPONENT_DIRECTIONAL_LIGHT => match serde_json::from_value::<DirectionalLight>(data) {
                Ok(l) => {
                    self.directional_lights.insert(idx, l);
                }
                Err(e) => {
                    tracing::warn!("invalid core:directional_light data: {e}");
                    return false;
                }
            },
            COMPONENT_POINT_LIGHT => match serde_json::from_value::<PointLight>(data) {
                Ok(l) => {
                    self.point_lights.insert(idx, l);
                }
                Err(e) => {
                    tracing::warn!("invalid core:point_light data: {e}");
                    return false;
                }
            },
            COMPONENT_SPOT_LIGHT => match serde_json::from_value::<SpotLight>(data) {
                Ok(l) => {
                    self.spot_lights.insert(idx, l);
                }
                Err(e) => {
                    tracing::warn!("invalid core:spot_light data: {e}");
                    return false;
                }
            },
            COMPONENT_SCREEN_PANEL => match serde_json::from_value::<ScreenPanel>(data) {
                Ok(panel) => {
                    self.screen_panels.insert(idx, panel);
                }
                Err(e) => {
                    tracing::warn!("invalid core:screen_panel data: {e}");
                    return false;
                }
            },
            COMPONENT_LIGHT_VOLUME => match serde_json::from_value::<LightVolume>(data) {
                Ok(l) => {
                    self.light_volumes.insert(idx, l);
                }
                Err(e) => {
                    tracing::warn!("invalid core:light_volume data: {e}");
                    return false;
                }
            },
            _ if self.component_types.contains_key(type_id)
                || self.allow_missing_components
                || !type_id.starts_with("core:")
                || matches!(
                    type_id,
                    "core:physics_world"
                        | "core:rigid_body"
                        | "core:collider"
                        | "core:joint"
                        | "core:physics_status"
                ) =>
            {
                Arc::make_mut(self.custom.entry(type_id.to_owned()).or_default())
                    .insert(idx, Arc::new(data));
            }
            _ => return false,
        }
        true
    }

    /// Remove a component. Returns false if the entity is stale or had no such component.
    pub fn remove_component(&mut self, id: &EntityId, type_id: &str) -> bool {
        if !self.allocator.is_alive(id) {
            return false;
        }
        self.mark_component(*id, type_id);
        if type_id == "core:transform" {
            self.mark_hierarchy(*id);
        }
        let idx = id.index;
        self.script_state.structure();
        if let Some(instances) = self.component_instances.get_mut(type_id) {
            instances.remove(&idx);
        }
        match type_id {
            "core:entity" | "core:world_transform" | super::COMPONENT_RIGID_BODY_STATE => false,
            COMPONENT_TRANSFORM => self.transforms.remove(&idx).is_some(),
            COMPONENT_SPRITE_RENDERER => self.sprite_renderers.remove(&idx).is_some(),
            COMPONENT_TEXT_RENDERER => self.text_renderers.remove(&idx).is_some(),
            COMPONENT_SCREEN_PANEL => self.screen_panels.remove(&idx).is_some(),
            COMPONENT_CAMERA => self.camera_components.remove(&idx).is_some(),
            COMPONENT_MESH_RENDERER => self.mesh_renderers.remove(&idx).is_some(),
            COMPONENT_AMBIENT_LIGHT => self.ambient_lights.remove(&idx).is_some(),
            COMPONENT_DIRECTIONAL_LIGHT => self.directional_lights.remove(&idx).is_some(),
            COMPONENT_POINT_LIGHT => self.point_lights.remove(&idx).is_some(),
            COMPONENT_SPOT_LIGHT => self.spot_lights.remove(&idx).is_some(),
            COMPONENT_LIGHT_VOLUME => self.light_volumes.remove(&idx).is_some(),
            _ => self
                .custom
                .get_mut(type_id)
                .and_then(|m| Arc::make_mut(m).remove(&idx))
                .is_some(),
        }
    }

    /// Get a component value. Returns None if entity is stale or has no such component.
    pub fn get_component(&self, id: &EntityId, type_id: &str) -> Option<serde_json::Value> {
        if !self.allocator.is_alive(id) {
            return None;
        }
        let idx = id.index;
        match type_id {
            "core:world_transform" => self
                .world_transform(id)
                .and_then(|value| serde_json::to_value(value).ok()),
            "core:entity" => {
                Some(serde_json::json!({"enabled":self.enabled(id),"active":self.is_active(id)}))
            }
            super::COMPONENT_RIGID_BODY_STATE => self
                .rigid_body_states
                .get(&idx)
                .and_then(|state| serde_json::to_value(state).ok()),
            COMPONENT_TRANSFORM => self
                .transforms
                .get(&idx)
                .and_then(|t| serde_json::to_value(t).ok()),
            COMPONENT_SPRITE_RENDERER => self
                .sprite_renderers
                .get(&idx)
                .and_then(|s| serde_json::to_value(s).ok()),
            COMPONENT_TEXT_RENDERER => self
                .text_renderers
                .get(&idx)
                .and_then(|t| serde_json::to_value(t).ok()),
            COMPONENT_CAMERA => self
                .camera_components
                .get(&idx)
                .and_then(|c| serde_json::to_value(c).ok()),
            COMPONENT_MESH_RENDERER => self
                .mesh_renderers
                .get(&idx)
                .and_then(|m| serde_json::to_value(m).ok()),
            COMPONENT_AMBIENT_LIGHT => self
                .ambient_lights
                .get(&idx)
                .and_then(|l| serde_json::to_value(l).ok()),
            COMPONENT_DIRECTIONAL_LIGHT => self
                .directional_lights
                .get(&idx)
                .and_then(|l| serde_json::to_value(l).ok()),
            COMPONENT_POINT_LIGHT => self
                .point_lights
                .get(&idx)
                .and_then(|l| serde_json::to_value(l).ok()),
            COMPONENT_SCREEN_PANEL => self
                .screen_panels
                .get(&idx)
                .and_then(|v| serde_json::to_value(v).ok()),
            COMPONENT_LIGHT_VOLUME => self
                .light_volumes
                .get(&idx)
                .and_then(|v| serde_json::to_value(v).ok()),
            COMPONENT_SPOT_LIGHT => self
                .spot_lights
                .get(&idx)
                .and_then(|l| serde_json::to_value(l).ok()),
            _ => self
                .custom
                .get(type_id)?
                .get(&idx)
                .map(|value| (**value).clone()),
        }
    }

    /// Return all alive entities that have every component in `type_ids`,
    /// together with the values for those components.
    pub fn query(&self, type_ids: &[&str]) -> Vec<(EntityId, HashMap<String, serde_json::Value>)> {
        self.query_ids(type_ids)
            .into_iter()
            .filter_map(|id| {
                let mut components = HashMap::new();
                for &type_id in type_ids {
                    match self.get_component(&id, type_id) {
                        Some(v) => {
                            components.insert(type_id.to_owned(), v);
                        }
                        None => return None,
                    }
                }
                Some((id, components))
            })
            .collect()
    }
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod presentation_tests {
    use super::*;
    #[test]
    fn camera_reflection_overrides_round_trip_and_leave_legacy_cameras_alone() {
        use serde_json::json;
        let mut world = World::new();
        let id = world.create_entity();
        assert!(world.set_component(&id, COMPONENT_CAMERA, json!({})));
        assert!(
            world
                .get_component(&id, COMPONENT_CAMERA)
                .expect("camera")
                .get("reflections")
                .is_none()
        );
        let settings = json!({"quality":"low", "max_draws":110, "max_pixels":32768, "max_passes":1,
            "max_hz":18.0, "max_distance":2.5, "scene_distance":11.0, "max_triangles":24000});
        assert!(world.set_component(&id, COMPONENT_CAMERA, json!({"reflections":settings})));
        let value = world.get_component(&id, COMPONENT_CAMERA).expect("camera");
        assert_eq!(value["reflections"], settings);
        assert!(!world.set_component(
            &id,
            COMPONENT_CAMERA,
            json!({"reflections":{"max_passes":-1}})
        ));
    }

    #[test]
    fn offscreen_views_are_explicit_and_preserve_legacy_components() {
        use serde_json::json;
        let mut world = World::new();
        let source = world.create_entity();
        let target = json!({"name":"hall", "size":[512,768], "mirror":[1.25,2.0]});
        assert!(world.set_component(&source, COMPONENT_CAMERA, json!({"target":target})));
        assert_eq!(world.opening_camera(), None);
        let eye = world.create_entity();
        assert!(world.set_component(&eye, COMPONENT_CAMERA, json!({"znear":0.1})));
        assert_eq!(world.opening_camera(), Some(eye));
        assert!(world.set_enabled(&eye, false));
        assert_eq!(world.opening_camera(), None);
        let read = world
            .get_component(&source, COMPONENT_CAMERA)
            .expect("camera");
        assert_eq!(read["target"], target);
        let sprite = json!({"shader":"demo://screen.wgsl","cameraFeed":"hall","visibility":"main"});
        assert!(world.set_component(&source, COMPONENT_SPRITE_RENDERER, sprite));
        let read = world
            .get_component(&source, COMPONENT_SPRITE_RENDERER)
            .expect("sprite");
        assert_eq!(read["texture"], "");
        assert_eq!(read["cameraFeed"], "hall");
        assert_eq!(read["visibility"], "main");
        let legacy = json!({"texture":"demo://wall.png","shader":"demo://screen.wgsl"});
        assert!(world.set_component(&source, COMPONENT_SPRITE_RENDERER, legacy.clone()));
        assert_eq!(
            world.get_component(&source, COMPONENT_SPRITE_RENDERER),
            Some(legacy)
        );
    }

    #[test]
    fn published_tables_share_storage_until_a_write() -> anyhow::Result<()> {
        let mut world = World::new();
        let root = world.create_entity();
        let id = world.create_entity();
        assert!(world.set_parent(id, Some(root)));
        world.names.insert(id.index, "Door".into());
        world.tags.insert(id.index, vec!["open".into()]);
        world.mesh_renderers.insert(
            id.index,
            MeshRenderer {
                instance_data: None,
                mesh: "demo://door.glb".into(),
                geometry: None,
                shader: "demo://door.wgsl".into(),
                texture: None,
                scene: None,
                bake_occluder: false,
                cast_shadows: true,
                camera_feed: None,
                visibility: Default::default(),
            },
        );
        let shown = world.clone();
        assert!(Arc::ptr_eq(&shown.names.0, &world.names.0));
        assert!(Arc::ptr_eq(&shown.tags.0, &world.tags.0));
        assert!(Arc::ptr_eq(&shown.children.0, &world.children.0));
        assert!(Arc::ptr_eq(
            &shown.mesh_renderers.0,
            &world.mesh_renderers.0
        ));
        world.names.insert(id.index, "Window".into());
        world.tags.get_mut(&id.index).expect("tag").clear();
        world.mesh_renderers.get_mut(&id.index).expect("mesh").mesh = "demo://window.glb".into();
        assert!(world.set_parent(id, None));
        assert!(world.destroy_entity(id));
        assert_eq!(shown.names[&id.index], "Door");
        assert_eq!(shown.tags[&id.index], ["open"]);
        assert_eq!(shown.mesh_renderers[&id.index].mesh, "demo://door.glb");
        assert_eq!(shown.get_children(&root), [id]);
        let value = serde_json::to_value(&shown)?;
        assert_eq!(value["names"][id.index.to_string()], "Door");
        let restored: World = serde_json::from_value(value)?;
        assert_eq!(restored.get_children(&root), [id]);
        assert_eq!(restored.tags[&id.index], ["open"]);
        Ok(())
    }
    #[test]
    fn mobile_snapshot_keeps_render_hierarchy_without_simulation_rows() {
        let mut world = World::new();
        let parent = world.create_entity();
        let joint = world.create_entity();
        world.names.insert(joint.index, "hand".into());
        world.transforms.insert(
            parent.index,
            Transform {
                position: [1., 2., 3.],
                ..Default::default()
            },
        );
        world.transforms.insert(joint.index, Transform::default());
        world
            .component_instances
            .entry("example".into())
            .or_default()
            .insert(joint.index, 42);
        assert!(world.set_parent(joint, Some(parent)));
        let frame = world.render_snapshot();
        assert!(frame.component_instances.is_empty());
        assert_eq!(frame.world_transform(&joint), world.world_transform(&joint));
        world.destroy_entity(parent);
        assert!(frame.is_active(&joint));
        assert_eq!(frame.names[&joint.index], "hand");
        assert_eq!(frame.get_children(&parent), [joint]);
    }

    #[test]
    fn parent_chains_beyond_inline_storage_still_compose_root_first() {
        let mut world = World::new();
        let mut parent = None;
        for i in 0..28 {
            let id = world.create_entity();
            assert!(world.set_parent(id, parent));
            world.transforms.insert(
                id.index,
                Transform {
                    position: [1., 0., 0.],
                    scale: if i == 0 { [2., 1., 1.] } else { [1.; 3] },
                    ..Default::default()
                },
            );
            assert_eq!(
                world.world_transform(&id).expect("pose").position[0],
                1. + 2. * i as f32
            );
            parent = Some(id);
        }
    }
}
