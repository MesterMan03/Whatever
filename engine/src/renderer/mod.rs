mod camera;
mod context;
mod lighting;
mod mesh;
mod model;
mod scene;
mod text;
mod texture;
mod world;

pub use world::{apply_render_command, collect_lights, sync_render_transforms};

pub use camera::view_proj_from_entity;
pub(crate) use context::AcquiredFrame;
#[cfg(not(target_vendor = "uwp"))]
pub(crate) use context::FrameAcquirer;
pub use context::WgpuContext;
pub use lighting::{GpuDirectionalLight, GpuLightingData, GpuPointLight};
pub use mesh::{
    CpuMesh, MeshMaterial, MeshPrimitive, ModelNode, load_mesh_from_vfs, load_mesh_scene,
};
pub use scene::{MeshUpdateTarget, RenderContext, Scene, SpriteUpdateTarget, Vertex};
pub use text::GlyphonText;

mod render;
pub use render::{EguiOutput, Renderer};
