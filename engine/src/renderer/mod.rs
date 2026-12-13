mod camera;
mod camera_pass;
mod clusters;
mod context;
mod instancing;
mod lighting;
mod mesh;
mod model;
mod scene;
mod shadows;
mod text;
mod texture;
mod timestamps;
mod visibility;
mod volume;
mod world;

pub use world::{apply_render_command, collect_lights, sync_render_transforms};

pub use camera::view_proj_from_entity;
pub(crate) use clusters::for_local_lights;
pub use clusters::{FrameLights, LIGHT_LIMIT, LightStats, LocalLight};
pub use context::AcquiredFrame;
pub use context::WgpuContext;
pub use lighting::{GpuDirectionalLight, GpuLightingData, GpuPointLight, expand_shader};
pub use mesh::{
    CpuMesh, MeshMaterial, MeshPrimitive, ModelNode, load_mesh_from_vfs, load_mesh_scene,
};
pub use scene::{MeshUpdateTarget, RenderContext, Scene, SpriteUpdateTarget, Vertex};
pub use text::GlyphonText;

mod render;
pub use render::{EguiOutput, Renderer};
