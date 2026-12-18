mod components;
mod entity;
mod lifecycle;
mod query;
mod references;
mod registry;
mod tags;
mod world;
pub use references::{referenced_entity, resolve_references};
pub use registry::{ComponentDefinition, ComponentField, FieldEditor, is_native_component};
pub use tags::{MAX_ENTITY_TAGS, TagQuery, validate_tag, validate_tags};

#[allow(unused_imports)]
pub use components::{
    AmbientLight, COMPONENT_AMBIENT_LIGHT, COMPONENT_DIRECTIONAL_LIGHT, COMPONENT_LIGHT_VOLUME,
    COMPONENT_MESH_RENDERER, COMPONENT_POINT_LIGHT, COMPONENT_SPOT_LIGHT,
    COMPONENT_SPRITE_RENDERER, COMPONENT_TEXT_RENDERER, COMPONENT_TRANSFORM, CameraComponent,
    CameraTarget, DirectionalLight, LightMode, LightVolume, MeshGeometry, MeshRenderer, MistVolume,
    PointLight, ReflectionQuality, ReflectionSettings, SpotLight, SpriteRenderer, TextRenderer,
    Transform, ViewVisibility, VolumetricQuality,
};
pub use components::{COMPONENT_RIGID_BODY_STATE, RigidBodyState};
pub use components::{COMPONENT_SCREEN_PANEL, ScreenPanel, TextAlign};
pub use entity::EntityId;
pub(crate) use snapshot::entity_metadata;
pub use snapshot::entity_snapshot;
pub use world::{SharedRows, World};

#[cfg(test)]
pub(crate) use registry::register_test_component;

mod snapshot;
pub use snapshot::{EntityDelta, EntityMetadata, EntitySnapshot, SceneDelta, ScenePublisher};
