mod camera;
mod camera_pass;
mod clusters;
mod context;
mod cooked_mesh;
mod gpu;
pub(crate) mod graphics;
mod instancing;
mod lighting;
mod materials;
mod mesh;
pub(crate) mod mesh_info;
mod model;
mod model_inputs;
pub(crate) use model_inputs::relative as model_dependency;
#[cfg(not(target_arch = "wasm32"))]
mod opening;
mod planar;
mod reconstruction;
mod scene;
mod shadows;
mod skinning;
mod sprites;
mod surfaces;
mod text;
mod texture;
mod timestamps;
mod visibility;
mod volume;
mod volumetrics;
mod world;

pub use world::{RenderPoses, apply_render_command, collect_lights, sync_render_transforms};

pub use camera::view_proj_from_entity;
pub(crate) use clusters::for_local_lights;
pub use clusters::{FrameLights, LIGHT_LIMIT, LightStats, LocalLight};
pub use context::AcquiredFrame;
pub use context::WgpuContext;
pub use lighting::{GpuDirectionalLight, GpuLightingData, GpuPointLight, expand_shader};
pub(crate) use mesh::render_mesh;
pub use mesh::{
    CpuMesh, MeshMaterial, MeshPrimitive, ModelNode, load_mesh_from_vfs, load_mesh_scene,
};
#[cfg(not(target_arch = "wasm32"))]
pub use opening::OpeningScene;
pub use reconstruction::{PresentationSettings, Upscaler};
pub use scene::{MeshUpdateTarget, RenderContext, Scene, SpriteUpdateTarget, Vertex};
pub use text::GlyphonText;
pub use timestamps::{GpuSpan, GpuStage, GpuTimes, Submission, Work};

#[cfg(all(windows, not(target_vendor = "uwp")))]
mod fxc;
#[cfg(all(windows, not(target_vendor = "uwp")))]
mod fxc_archive;
#[cfg(all(windows, not(target_vendor = "uwp")))]
mod xbox_shaders;
#[cfg(all(windows, not(target_vendor = "uwp")))]
pub use xbox_shaders::precompile_xbox_shaders;

mod render;
pub use render::{EguiOutput, Renderer};
