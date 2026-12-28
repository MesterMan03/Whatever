//! Explicit fixed cells for tile maps, animation sheets and UI that already
//! computes its own UVs. Atlas packing is free to reorder sprites. A grid isn't.
use super::{Assets, Pixels, Recipe, Source};
use crate::vfs::Vfs;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Grid {
    pub columns: u32,
    pub cell: [u32; 2],
    pub tiles: Vec<String>,
}

impl Grid {
    pub(crate) fn size(&self) -> Result<[u32; 2]> {
        let [w, h] = self.cell;
        ensure!(
            (1..=8192).contains(&self.tiles.len()) && (1..=8192).contains(&self.columns),
            "grid requires 1–8192 tiles and columns"
        );
        let rows = (self.tiles.len() as u32).div_ceil(self.columns);
        let width = w.checked_mul(self.columns).context("grid width overflow")?;
        let height = h.checked_mul(rows).context("grid height overflow")?;
        ensure!(
            w > 0
                && h > 0
                && width <= 8192
                && height <= 8192
                && u64::from(width) * u64::from(height) * 4 <= 192 << 20,
            "grid dimensions {width}x{height} exceed the texture limit"
        );
        Ok([width, height])
    }

    pub(super) fn build(
        &self,
        assets: &Assets,
        vfs: &dyn Vfs,
        uri: &str,
        recipe: Recipe,
    ) -> Result<Pixels> {
        let size = self.size()?;
        let mut sources = Vec::with_capacity(self.tiles.len());
        let mut total = 0usize;
        for path in &self.tiles {
            let source = Source::open(vfs, path)?;
            total += source.buffered_len();
            ensure!(total <= 192 << 20, "grid source data exceeds 192 MiB");
            sources.push(source);
        }
        let ids: Vec<_> = sources.iter().map(|s| s.id).collect();
        let tile_recipe = Recipe {
            size: Some(self.cell),
            ..recipe
        };
        let pixels: Pixels = assets
            .store
            .get(uri, "grid-v2", (self.columns, tile_recipe), &ids, || {
                let [w, h] = self.cell;
                let mut data = vec![0; (size[0] * size[1] * 4) as usize];
                for (i, (path, source)) in self.tiles.iter().zip(sources).enumerate() {
                    let image = assets.from_source(vfs, path, tile_recipe, source)?;
                    ensure!(
                        image.size == self.cell && image.levels == 1,
                        "unexpected tile dimensions for {path}"
                    );
                    let x = (i as u32 % self.columns) * w;
                    let y = (i as u32 / self.columns) * h;
                    for (line, row) in image.data.chunks_exact((4 * w) as usize).enumerate() {
                        let offset = (((y + line as u32) * size[0] + x) * 4) as usize;
                        data[offset..offset + row.len()].copy_from_slice(row);
                    }
                }
                Ok(Pixels {
                    size,
                    levels: 1,
                    data,
                })
            })
            .with_context(|| format!("cook grid '{uri}'"))?;
        ensure!(
            pixels.size == size && pixels.levels == 1,
            "invalid cached grid dimensions"
        );
        Ok(pixels)
    }
}
