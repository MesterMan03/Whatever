use serde::{Deserialize, Serialize};

pub const COMPONENT_RIGID_BODY_STATE: &str = "core:rigid_body_state";

/// Compact native snapshot. Serialize only when a mod explicitly reads this component.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RigidBodyState {
    #[serde(
        serialize_with = "super::references::serialize_reference",
        deserialize_with = "super::references::deserialize_reference"
    )]
    pub world: super::EntityId,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub linear_velocity: [f32; 3],
    pub angular_velocity: [f32; 3],
    pub sleeping: bool,
    pub mass: f32,
    pub center_of_mass: [f32; 3],
    pub tick_number: u64,
}

pub const COMPONENT_TRANSFORM: &str = "core:transform";
pub const COMPONENT_SPRITE_RENDERER: &str = "core:sprite_renderer";
pub const COMPONENT_TEXT_RENDERER: &str = "core:text_renderer";
pub const COMPONENT_CAMERA: &str = "core:camera";
pub const COMPONENT_SCREEN_PANEL: &str = "core:screen_panel";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
}

/// Screen space in virtual points at 720 units per viewport height. All
/// colours are unpremultiplied RGBA. Layout is independent of 3D transforms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ScreenPanel {
    /// Positive values render the panel tree to this entity's mesh or sprite
    /// at the requested pixels per local unit, independent of camera motion.
    pub surface_scale: f32,
    pub anchor: [f32; 2],
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub text: String,
    pub color: [f32; 4],
    pub background: [f32; 4],
    pub border: [f32; 4],
    pub border_width: f32,
    pub circle: bool,
    pub corner_radius: f32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<Vec<[f32; 2]>>,
    pub fill_paths: bool,
    pub stroke_width: f32,
    pub padding: f32,
    pub font_size: f32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font: String,
    pub letter_spacing: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_end: Option<[f32; 4]>,
    pub monospace: bool,
    pub align: TextAlign,
    pub order: i32,
}
impl Default for ScreenPanel {
    fn default() -> Self {
        Self {
            surface_scale: 0.,
            anchor: [0., 0.],
            offset: [0., 0.],
            size: [240., 44.],
            text: String::new(),
            color: [1.; 4],
            background: [0.; 4],
            border: [1.; 4],
            border_width: 0.,
            circle: false,
            corner_radius: 0.,
            paths: Vec::new(),
            fill_paths: false,
            stroke_width: 1.,
            padding: 8.,
            font_size: 18.,
            font: String::new(),
            letter_spacing: 0.,
            background_end: None,
            monospace: false,
            align: TextAlign::Left,
            order: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Transform {
    pub position: [f32; 3],
    /// Quaternion in xyzw order.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl Default for Transform {
    fn default() -> Self {
        Transform {
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
        }
    }
}

/// Which colour passes may draw the object. Shared shadow maps only
/// include objects that are visible in both kinds of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewVisibility {
    #[default]
    Both,
    Main,
    Camera,
}

impl ViewVisibility {
    pub fn is_default(&self) -> bool {
        *self == Self::Both
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SpriteRenderer {
    /// VFS path to the texture, e.g. `"my_mod://textures/player.png"`.
    /// Omit for a camera screen with a white fallback.
    #[serde(default)]
    pub texture: String,
    /// VFS path to a WGSL shader that satisfies the engine shader contract.
    pub shader: String,
    #[serde(
        default,
        rename = "cameraFeed",
        skip_serializing_if = "Option::is_none"
    )]
    pub camera_feed: Option<String>,
    #[serde(default, skip_serializing_if = "ViewVisibility::is_default")]
    pub visibility: ViewVisibility,
}

pub const COMPONENT_MESH_RENDERER: &str = "core:mesh_renderer";

/// A small local-space triangle list. Snapshots share it until explicitly replaced.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MeshGeometry {
    pub vertices: Vec<[f32; 8]>,
    pub indices: Vec<u32>,
    pub double_sided: bool,
}

impl MeshGeometry {
    fn valid(&self) -> bool {
        (3..=65536).contains(&self.vertices.len())
            && (3..=393216).contains(&self.indices.len())
            && self.indices.len().is_multiple_of(3)
            && self
                .indices
                .iter()
                .all(|&i| (i as usize) < self.vertices.len())
            && self.vertices.iter().flatten().all(|x| x.is_finite())
    }

    /// Typed-array uploads have the same layout and limits as inline JSON.
    /// Validate the entire packet before changing the live renderer.
    pub(crate) fn from_packet(count: usize, double_sided: bool, bytes: &[u8]) -> Option<Self> {
        if !(3..=65536).contains(&count) {
            return None;
        }
        let (points, faces) = bytes.split_at_checked(count * 32)?;
        if !(12..=393216 * 4).contains(&faces.len()) || !faces.len().is_multiple_of(12) {
            return None;
        }
        let mesh = Self {
            vertices: points
                .as_chunks::<32>()
                .0
                .iter()
                .map(|point| bytemuck::pod_read_unaligned(point))
                .collect(),
            indices: faces
                .as_chunks::<4>()
                .0
                .iter()
                .map(|index| bytemuck::pod_read_unaligned(index))
                .collect(),
            double_sided,
        };
        mesh.valid().then_some(mesh)
    }
}

impl<'de> Deserialize<'de> for MeshGeometry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            vertices: Vec<[f32; 8]>,
            indices: Vec<u32>,
            #[serde(default)]
            double_sided: bool,
        }
        let data = Data::deserialize(deserializer)?;
        let geometry = Self {
            vertices: data.vertices,
            indices: data.indices,
            double_sided: data.double_sided,
        };
        if !geometry.valid() {
            return Err(serde::de::Error::custom("invalid indexed mesh geometry"));
        }
        Ok(geometry)
    }
}

/// Renders arbitrary geometry loaded from a mesh file or supplied inline.
///
/// The mesh file format is detected from the file extension:
/// - `.json` — `{"vertices":[[x,y,z,u,v],...], "indices":[...]}`
/// - `.obj`  — Wavefront OBJ (materials are ignored)
/// - Self-contained GLB / glTF 2.0 static scenes, including embedded base colors.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MeshRenderer {
    /// VFS path to the mesh file, used when geometry is absent.
    #[serde(default)]
    pub mesh: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<std::sync::Arc<MeshGeometry>>,
    /// Four per-draw parameters at location 7 for opt-in instanced mesh shaders.
    #[serde(
        default,
        rename = "instanceData",
        skip_serializing_if = "Option::is_none"
    )]
    pub instance_data: Option<[f32; 4]>,
    /// Opt in immovable shadow casters for offline light volumes.
    #[serde(default, rename = "bakeOccluder")]
    pub bake_occluder: bool,
    /// Opaque caster in the live local-light depth passes.
    #[serde(default, rename = "castShadows")]
    pub cast_shadows: bool,
    /// VFS path to a WGSL shader that satisfies the engine shader contract.
    pub shader: String,
    /// Optional glTF scene name. The default scene is used when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<String>,
    /// Optional texture override for every primitive. Otherwise use its imported base color.
    #[serde(default)]
    pub texture: Option<String>,
    #[serde(
        default,
        rename = "cameraFeed",
        skip_serializing_if = "Option::is_none"
    )]
    pub camera_feed: Option<String>,
    #[serde(default, skip_serializing_if = "ViewVisibility::is_default")]
    pub visibility: ViewVisibility,
}

pub const COMPONENT_LIGHT_VOLUME: &str = "core:light_volume";

/// Axis-aligned volume centred on the world transform. Dimensions are
/// expressed in world units. Gain is a runtime control, the others bake.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct LightVolume {
    pub asset: String,
    pub size: [f32; 3],
    pub spacing: f32,
    pub gain: f32,
    pub indirect: f32,
}
impl Default for LightVolume {
    fn default() -> Self {
        Self {
            asset: String::new(),
            size: [16., 8., 16.],
            spacing: 0.5,
            gain: 1.,
            indirect: 0.35,
        }
    }
}

pub const COMPONENT_AMBIENT_LIGHT: &str = "core:ambient_light";

/// Global ambient light — every surface receives this regardless of orientation.
/// If multiple entities have this component their contributions are summed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AmbientLight {
    /// RGB colour, each channel `[0.0, 1.0]`.  Defaults to white.
    #[serde(default = "default_light_color")]
    pub color: [f32; 3],
    /// Brightness multiplier.  Defaults to `0.1`.
    #[serde(default = "default_ambient_intensity")]
    pub intensity: f32,
}

fn default_ambient_intensity() -> f32 {
    0.1
}

pub const COMPONENT_DIRECTIONAL_LIGHT: &str = "core:directional_light";

/// Infinite-distance directional light (like the sun).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectionalLight {
    /// Normalized world-space direction toward the light source.
    pub direction: [f32; 3],
    /// RGB colour, each channel `[0.0, 1.0]`.
    #[serde(default = "default_light_color")]
    pub color: [f32; 3],
    /// Brightness multiplier.
    #[serde(default = "default_light_intensity")]
    pub intensity: f32,
    /// Reserve one orthographic live shadow face centered on the light entity.
    #[serde(default)]
    pub shadows: bool,
    #[serde(default = "default_point_light_range", rename = "shadowRadius")]
    pub shadow_radius: f32,
}

/// Realtime by default, preserving projects that have never built lighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightMode {
    #[default]
    Realtime,
    Baked,
    Mixed,
}

pub const COMPONENT_SPOT_LIGHT: &str = "core:spot_light";

/// Spotlights point along the transform's local -Z axis. Both angles are
/// measured from that axis, in degrees. Scale never changes range.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpotLight {
    #[serde(flatten)]
    pub light: PointLight,
    #[serde(default = "default_inner_degrees")]
    pub inner_degrees: f32,
    #[serde(default = "default_outer_degrees")]
    pub outer_degrees: f32,
}
fn default_inner_degrees() -> f32 {
    18.0
}
fn default_outer_degrees() -> f32 {
    28.0
}

pub const COMPONENT_POINT_LIGHT: &str = "core:point_light";

/// Omnidirectional point light.  Position is read from the entity's `core:transform`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PointLight {
    /// RGB colour, each channel `[0.0, 1.0]`.
    #[serde(default = "default_light_color")]
    pub color: [f32; 3],
    /// Brightness multiplier.
    #[serde(default = "default_light_intensity")]
    pub intensity: f32,
    /// Maximum illumination radius in world units.
    #[serde(default = "default_point_light_range")]
    pub range: f32,
    #[serde(default)]
    pub mode: LightMode,
    /// Request shadow maps for the live direct component of this light.
    #[serde(default)]
    pub shadows: bool,
    /// Scale of light scattered along the view ray. Zero leaves the light surface-only.
    #[serde(default)]
    pub scattering: f32,
}

fn default_light_color() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}
fn default_light_intensity() -> f32 {
    1.0
}
fn default_point_light_range() -> f32 {
    10.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TextRenderer {
    pub text: String,
    /// VFS path to a TTF/OTF font.
    pub font: String,
    /// VFS path to a WGSL shader that satisfies the engine shader contract.
    pub shader: String,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// RGBA colour, each channel in `[0.0, 1.0]`. Defaults to opaque white.
    #[serde(default = "default_color")]
    pub color: [f32; 4],
}

/// A named live material texture. A mirror uses the camera transform as
/// the centre of its aperture, with +Z pointing out of the glass.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraTarget {
    pub name: String,
    pub size: [u32; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<[f32; 2]>,
}

/// A budget belongs to the screen camera, never to an individual pane.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReflectionQuality {
    Off,
    Low,
    #[default]
    Balanced,
    High,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReflectionSettings {
    pub quality: ReflectionQuality,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_distance: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scene_distance: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hz: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_passes: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_pixels: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_triangles: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_draws: Option<u32>,
}

/// Optional screen-camera light integration. No effect or intermediate
/// textures are required for scenes without participating media.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VolumetricQuality {
    #[default]
    Off,
    Low,
    Balanced,
    High,
}

/// Axis-aligned, feathered layer of moving mist in world space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MistVolume {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub color: [f32; 3],
    pub density: f32,
}

/// Camera component.  The entity whose ID is passed to `Engine.setMainCamera`
/// is used as the scene camera.  The camera's position and orientation are
/// read from the entity's `core:transform` each frame.
///
/// `fovy_degrees` — vertical field-of-view in degrees (default 45).
/// `znear` / `zfar` — near/far clip planes (defaults 0.1 / 1000.0).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CameraComponent {
    #[serde(default = "default_fovy_degrees")]
    pub fovy_degrees: f32,
    #[serde(default = "default_znear")]
    pub znear: f32,
    #[serde(default = "default_zfar")]
    pub zfar: f32,
    /// Optional fullscreen camera shader, resolved from the owning mod's VFS.
    #[serde(default)]
    pub post_shader: Option<String>,
    /// Two shader-defined vec4 values, independent of the pipeline cache key.
    #[serde(default)]
    pub post_params: [f32; 8],
    /// 1 (default) or 4 samples per pixel. The UI always renders at one sample.
    #[serde(default = "one_sample")]
    pub msaa: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<CameraTarget>,
    /// Optional per-frame limits shared by all planar materials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reflections: Option<ReflectionSettings>,
    #[serde(default)]
    pub volumetrics: VolumetricQuality,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mist: Vec<MistVolume>,
}
fn one_sample() -> u32 {
    1
}

impl Default for CameraComponent {
    fn default() -> Self {
        CameraComponent {
            fovy_degrees: default_fovy_degrees(),
            znear: default_znear(),
            zfar: default_zfar(),
            post_shader: None,
            post_params: [0.; 8],
            msaa: 1,
            target: None,
            reflections: None,
            volumetrics: VolumetricQuality::Off,
            mist: Vec::new(),
        }
    }
}

fn default_fovy_degrees() -> f32 {
    45.0
}
fn default_znear() -> f32 {
    0.1
}
fn default_zfar() -> f32 {
    1000.0
}

fn default_font_size() -> f32 {
    24.0
}
fn default_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}
