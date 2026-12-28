//! Wire descriptions and the validated, backend-independent draw contract.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;

pub type Id = u32;
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Binding {
    Uniform,
    Storage,
    WriteStorage,
    Texture,
    TextureArray,
    Depth,
    Sampler,
    ComparisonSampler,
}

macro_rules! options {
 ($name:ident => $gpu:ident { $($text:literal => $variant:ident),+ $(,)? }) => {
   #[derive(Clone,Copy,Debug,Deserialize,PartialEq,Eq)]
   pub enum $name { $(#[serde(rename=$text)] $variant),+ }
   impl From<$name> for wgpu::$gpu {
      fn from(value:$name)->Self {match value { $($name::$variant => Self::$variant),+ }}
   }
 };
}
options!(Format => TextureFormat {
 "rgba8unorm"=>Rgba8Unorm, "rgba8unorm-srgb"=>Rgba8UnormSrgb,
 "r8unorm"=>R8Unorm, "rg8unorm"=>Rg8Unorm, "rgba16float"=>Rgba16Float,"depth32float"=>Depth32Float
});
options!(AttributeType => VertexFormat {
 "float32"=>Float32, "float32x2"=>Float32x2, "float32x3"=>Float32x3, "float32x4"=>Float32x4,
 "uint32"=>Uint32, "uint32x2"=>Uint32x2, "uint32x3"=>Uint32x3, "uint32x4"=>Uint32x4, "unorm8x4"=>Unorm8x4
});
options!(Topology => PrimitiveTopology {
 "triangle-list"=>TriangleList,"triangle-strip"=>TriangleStrip,"line-list"=>LineList,"line-strip"=>LineStrip,"point-list"=>PointList
});
options!(Compare => CompareFunction { "less"=>Less, "less-equal"=>LessEqual, "greater"=>Greater, "greater-equal"=>GreaterEqual, "equal"=>Equal, "always"=>Always });
options!(Index => IndexFormat { "uint16"=>Uint16, "uint32"=>Uint32 });
options!(Step => VertexStepMode { "vertex"=>Vertex, "instance"=>Instance });
options!(Address => AddressMode {"clamp"=>ClampToEdge,"repeat"=>Repeat,"mirror"=>MirrorRepeat});
options!(Filter => FilterMode {"nearest"=>Nearest, "linear"=>Linear});
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Cull {
    None,
    Front,
    Back,
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Blend {
    Opaque,
    Alpha,
    Add,
}
#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Update {
    Always,
    Manual,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Attribute {
    pub location: u32,
    pub offset: u32,
    pub format: AttributeType,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layout {
    pub stride: u32,
    pub step_mode: Option<Step>,
    pub attributes: Vec<Attribute>,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Indices {
    pub buffer: Id,
    pub format: Option<Index>,
    pub count: u32,
    #[serde(default)]
    pub first: u32,
    #[serde(default)]
    pub base_vertex: i32,
}
impl Indices {
    pub fn format(&self) -> wgpu::IndexFormat {
        self.format.unwrap_or(Index::Uint32).into()
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Draw {
    pub pipeline: Id,
    #[serde(default)]
    pub bindings: Vec<Id>,
    #[serde(default)]
    pub buffers: Vec<Id>,
    pub vertex_count: Option<u32>,
    pub indices: Option<Indices>,
    #[serde(default = "one")]
    pub instance_count: u32,
    #[serde(default)]
    pub first_vertex: u32,
    #[serde(default)]
    pub first_instance: u32,
}
fn one() -> u32 {
    1
}
fn yes() -> bool {
    true
}
fn rgba() -> Format {
    Format::Rgba8Unorm
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    #[serde(default = "rgba")]
    pub format: Format,
    #[serde(default = "one", rename = "mipLevels")]
    pub mip_levels: u32,
    #[serde(default = "one")]
    pub layers: u32,
    #[serde(default)]
    pub history: bool,
}
impl Image {
    /// Match the existing mip-major Graphics upload contract without exposing
    /// any host paths or relaxing the owner-only file rule for raw GPU reads.
    pub(super) fn load_material(
        &self,
        vfs: &dyn crate::vfs::Vfs,
        owner: &str,
        uri: &str,
    ) -> Result<Vec<u8>> {
        use crate::cooking::Color;
        self.bytes()?;
        let assets = vfs.cooking().context("missing material registry")?;
        let mat = assets
            .materials
            .get(uri)
            .with_context(|| format!("unknown material {uri}"))?;
        ensure!(
            (mat.grid.is_some() && self.layers == 1)
                || (mat.array() && mat.layers.len() == self.layers as usize),
            "material layer count mismatch"
        );
        let recipe = mat.settings;
        let format = match recipe.color {
            Color::Srgb => Format::Rgba8UnormSrgb,
            Color::Linear => Format::Rgba8Unorm,
        };
        ensure!(
            self.format == format,
            "material color space or format mismatch"
        );
        let [w, h] = if let Some(grid) = &mat.grid {
            grid.size()?
        } else {
            recipe.size.context("array material requires dimensions")?
        };
        let levels = if recipe.mipmaps {
            w.max(h).ilog2() + 1
        } else {
            1
        };
        let first = levels
            .checked_sub(self.mip_levels)
            .context("missing material mip levels")?;
        ensure!(
            (w >> first).max(1) == self.width && (h >> first).max(1) == self.height,
            "material dimensions or mip count mismatch"
        );
        assets.material_bytes(vfs, uri, Some(owner), first)
    }

    pub fn bpp(&self) -> u32 {
        match self.format {
            Format::R8Unorm => 1,
            Format::Rg8Unorm => 2,
            Format::Rgba16Float => 8,
            _ => 4,
        }
    }
    pub fn bytes(&self) -> Result<usize> {
        ensure!(
            (1..=4096).contains(&self.width) && (1..=4096).contains(&self.height),
            "invalid graphics image dimensions"
        );
        ensure!(
            (1..=self.width.max(self.height).ilog2() + 1).contains(&self.mip_levels)
                && (1..=256).contains(&self.layers),
            "invalid image layers or mip level count"
        );
        let bytes: u64 = (0..self.mip_levels)
            .map(|m| {
                u64::from((self.width >> m).max(1) * (self.height >> m).max(1) * self.bpp())
                    * u64::from(self.layers)
            })
            .sum();
        ensure!(bytes <= 192 << 20, "image exceeds 192 MiB");
        Ok(bytes as usize)
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Pipeline {
    pub shader: String,
    pub vertex: Option<String>,
    pub fragment: Option<String>,
    pub topology: Option<Topology>,
    pub cull: Option<Cull>,
    pub blend: Option<Blend>,
    pub color_write: Option<bool>,
    pub depth_write: Option<bool>,
    pub depth_compare: Option<Compare>,
    #[serde(default)]
    pub buffers: Vec<Layout>,
    #[serde(default)]
    pub bindings: Vec<Binding>,
}
impl Pipeline {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.buffers.len() <= 8, "too many vertex buffers");
        let mut locations = 0u32;
        for layout in &self.buffers {
            ensure!(
                !layout.attributes.is_empty()
                    && (4..=2048).contains(&layout.stride)
                    && layout.stride % 4 == 0,
                "invalid vertex stride or attribute list"
            );
            for a in &layout.attributes {
                let end = u64::from(a.offset) + wgpu::VertexFormat::from(a.format).size();
                ensure!(
                    a.location < 16 && locations & (1 << a.location) == 0,
                    "duplicate or invalid vertex location"
                );
                ensure!(
                    a.offset % 4 == 0 && end <= u64::from(layout.stride),
                    "vertex attribute outside stride"
                );
                locations |= 1 << a.location;
            }
        }
        ensure!(
            !self.bindings.contains(&Binding::WriteStorage),
            "writable storage is compute only"
        );
        Ok(())
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenderPass {
    pub color: Option<Id>,
    pub depth: Option<Id>,
    pub visibility: Option<crate::ecs::ViewVisibility>,
    #[serde(default = "one")]
    pub samples: u32,
    pub clear_color: Option<[f32; 4]>,
    pub clear_depth: Option<f32>,
    pub update: Option<Update>,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub draws: Vec<Draw>,
}
impl RenderPass {
    pub fn main(&self) -> bool {
        self.color.is_none() && self.depth.is_none()
    }
}
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ComputePass {
    pub pipeline: Id,
    pub bindings: Vec<Id>,
    pub groups: [u32; 3],
    pub update: Option<Update>,
    #[serde(default = "yes")]
    pub enabled: bool,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum Spec {
    Buffer {
        size: u32,
    },
    Texture(Image),
    Target(Image),
    Surface {
        name: String,
        texture: Id,
        sampler: Id,
    },
    Sampler {
        filter: Option<Filter>,
        address: Option<Address>,
        anisotropy: Option<u16>,
        compare: Option<Compare>,
    },
    Pipeline(Pipeline),
    ComputePipeline {
        shader: String,
        entry: Option<String>,
        bindings: Vec<Binding>,
    },
    RenderPass(RenderPass),
    ComputePass(ComputePass),
}
impl Spec {
    pub fn references(&self, id: Id) -> bool {
        match self {
            Self::RenderPass(p) => {
                p.color == Some(id)
                    || p.depth == Some(id)
                    || p.draws.iter().any(|d| {
                        d.pipeline == id
                            || d.indices.as_ref().is_some_and(|s| s.buffer == id)
                            || d.bindings.contains(&id)
                            || d.buffers.contains(&id)
                    })
            }
            Self::Surface {
                texture, sampler, ..
            } => *texture == id || *sampler == id,
            Self::ComputePass(p) => p.pipeline == id || p.bindings.contains(&id),
            _ => false,
        }
    }
    pub fn bindings(&self) -> &[Binding] {
        match self {
            Self::Pipeline(p) => &p.bindings,
            Self::ComputePipeline { bindings, .. } => bindings,
            _ => &[],
        }
    }
    pub fn size(&self) -> Result<usize> {
        match self {
            Self::Buffer { size } => {
                ensure!(
                    *size > 0 && *size <= 32 << 20 && size % 4 == 0,
                    "buffer size must be 4-byte aligned and at most 32 MiB"
                );
                Ok(*size as usize)
            }
            Self::Texture(image) => {
                ensure!(!image.history, "only render targets can hold history");
                ensure!(
                    image.format != Format::Depth32Float,
                    "depth requires a render target"
                );
                image.bytes()
            }
            Self::Target(image) => {
                ensure!(
                    image.layers == 1 && image.mip_levels == 1,
                    "render target must be single-layer, single-level"
                );
                image.bytes()
            }
            Self::Sampler {
                filter,
                anisotropy: Some(n),
                ..
            } => {
                ensure!(
                    (1..=16).contains(n) && (*n == 1 || *filter == Some(Filter::Linear)),
                    "anisotropy requires linear filtering and a value from 1 to 16"
                );
                Ok(0)
            }
            _ => Ok(0),
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dispatch {
    pub id: Id,
    pub groups: [u32; 3],
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Action {
    LoadAsset {
        id: Id,
        path: String,
    },
    Create {
        descriptor: Spec,
    },
    Destroy {
        id: Id,
    },
    Enable {
        id: Id,
        enabled: bool,
    },
    Invalidate {
        id: Id,
    },
    Dispatch {
        steps: Vec<Dispatch>,
        buffer: Id,
        offset: u32,
        length: u32,
    },
    Draws {
        id: Id,
        draws: Vec<Draw>,
    },
}
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upload {
    pub id: Id,
    pub offset: Option<u32>,
    pub region: Option<Region>,
}
impl Upload {
    pub fn range(&self, spec: &Spec, len: usize) -> Result<Region> {
        let (r, byte_len) = match spec {
            Spec::Buffer { size } if self.region.is_none() => {
                let x = self.offset.unwrap_or_default();
                let width = u32::try_from(len)?;
                ensure!(
                    x.is_multiple_of(4)
                        && width.is_multiple_of(4)
                        && width <= size.saturating_sub(x),
                    "unaligned or out-of-range buffer write"
                );
                (
                    Region {
                        x,
                        y: 0,
                        width,
                        height: 1,
                    },
                    width,
                )
            }
            Spec::Texture(image) if self.offset.is_none() => {
                let r = self.region.unwrap_or(Region {
                    x: 0,
                    y: 0,
                    width: image.width,
                    height: image.height,
                });
                ensure!(
                    r.width <= image.width.saturating_sub(r.x)
                        && r.height <= image.height.saturating_sub(r.y),
                    "texture region is out of bounds"
                );
                if self.region.is_some() {
                    ensure!(
                        image.mip_levels == 1 && image.layers == 1,
                        "array and mipmapped images require a complete upload"
                    );
                    (r, r.width * r.height * image.bpp())
                } else {
                    (r, u32::try_from(image.bytes()?)?)
                }
            }
            _ => anyhow::bail!("resource is not writable with these parameters"),
        };
        ensure!(
            len != 0 && len == usize::try_from(byte_len).context("oversized upload")?,
            "incorrect graphics write length"
        );
        Ok(r)
    }
}
