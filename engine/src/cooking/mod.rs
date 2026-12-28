mod atlas;
mod bindings;
mod cache;
mod grid;
mod image;
mod plan;
mod prepare;
mod ready;
mod resize;
mod scenes;
mod usage;

pub(crate) use bindings::{resolve_material, uses_array, uses_atlas, validate_sprite};
pub(crate) use cache::{Artifact, Source};
pub(crate) use image::Pixels;
pub use plan::Assets;
pub(crate) use plan::{Color, Filter, Material, Recipe, Wrap};
pub use prepare::{CookOptions, Report, cook_project, export_material};

#[cfg(test)]
mod tests;
