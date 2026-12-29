use super::{Artifact, Assets, Pixels, Recipe, Source};
use crate::vfs::Vfs;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub(crate) struct Atlas {
    pub pages: Vec<Pixels>,
    pub regions: Vec<Region>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub(crate) struct Region {
    pub page: usize,
    pub rect: [u32; 4],
}

impl Region {
    pub fn uv(self, [w, h]: [u32; 2]) -> [f32; 4] {
        let [x, y, a, b] = self.rect;
        [
            x as f32 / w as f32,
            y as f32 / h as f32,
            a as f32 / w as f32,
            b as f32 / h as f32,
        ]
    }
}

impl Artifact for Atlas {
    fn encode(&self) -> Result<Option<Vec<u8>>> {
        let header = serde_json::to_vec(&(
            self.pages.iter().map(|p| p.size).collect::<Vec<_>>(),
            &self.regions,
        ))?;
        let mut bytes = Vec::new();
        bytes.extend(u32::try_from(header.len())?.to_le_bytes());
        bytes.extend(header);
        for page in &self.pages {
            bytes.extend_from_slice(&page.data);
        }
        Ok(Some(bytes))
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let (size, rest) = bytes.split_at_checked(4).context("short atlas")?;
        let n = u32::from_le_bytes(size.try_into()?) as usize;
        ensure!(n <= 2 << 20, "atlas header too large");
        let (meta, mut data) = rest.split_at_checked(n).context("invalid atlas header")?;
        let (sizes, regions): (Vec<[u32; 2]>, Vec<Region>) = serde_json::from_slice(meta)?;
        ensure!(
            !sizes.is_empty() && sizes.len() <= 256 && regions.len() <= 8192,
            "invalid atlas counts"
        );
        let mut pages = Vec::new();
        for [w, h] in sizes {
            ensure!(
                w > 0 && h > 0 && w <= 8192 && h <= 8192,
                "invalid atlas dimensions"
            );
            let (page, rest) = data
                .split_at_checked((w * h * 4) as usize)
                .context("truncated atlas page")?;
            pages.push(Pixels {
                size: [w, h],
                levels: 1,
                data: page.to_vec(),
            });
            data = rest;
        }
        ensure!(data.is_empty(), "trailing atlas bytes");
        for region in &regions {
            let [w, h] = pages.get(region.page).context("invalid page")?.size;
            let [x, y, a, b] = region.rect;
            ensure!(
                x < w && y < h && a > 0 && b > 0 && a <= w - x && b <= h - y,
                "invalid sprite rectangle"
            );
        }
        Ok(Self { pages, regions })
    }
}

fn extrude(dst: &mut Pixels, region: Region, src: &Pixels, pad: u32) {
    let [x, y, w, h] = region.rect;
    for j in 0..h + 2 * pad {
        let sy = j.saturating_sub(pad).min(h - 1);
        let start = (((y + j - pad) * dst.size[0] + x - pad) * 4) as usize;
        let row = &mut dst.data[start..][..((w + 2 * pad) * 4) as usize];
        let input = &src.data[(sy * w * 4) as usize..][..(w * 4) as usize];
        let mid = (pad * 4) as usize;
        row[mid..mid + input.len()].copy_from_slice(input);
        for col in 0..pad as usize {
            let at = col * 4;
            row[at..at + 4].copy_from_slice(&input[..4]);
            let end = mid + input.len() + at;
            row[end..end + 4].copy_from_slice(&input[input.len() - 4..]);
        }
    }
}

impl Atlas {
    pub(super) fn pack(images: &[Pixels], pad: u32, limit: u32) -> Result<Self> {
        // Stable height-sorted shelves. Preserve the URI order in the lookup table.
        let mut order: Vec<_> = (0..images.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse((images[i].size[1], images[i].size[0])));
        let mut regions = vec![Region::default(); images.len()];
        let (mut x, mut y, mut shelf) = (0, 0, 0);
        let mut sizes = vec![[0, 0]];
        for i in order {
            let [w, h] = images[i].size;
            let (a, b) = (w + 2 * pad, h + 2 * pad);
            ensure!(
                a <= limit && b <= limit,
                "sprite {w}x{h} with padding {pad} exceeds page_size {limit}"
            );
            if x + a > limit {
                y += shelf;
                x = 0;
                shelf = 0;
            }
            if y + b > limit {
                x = 0;
                y = 0;
                shelf = 0;
                sizes.push([0, 0]);
            }
            let page = sizes.len() - 1;
            regions[i] = Region {
                page,
                rect: [x + pad, y + pad, w, h],
            };
            x += a;
            shelf = shelf.max(b);
            sizes[page][0] = sizes[page][0].max(x);
            sizes[page][1] = y + shelf;
        }
        let total: u64 = sizes
            .iter()
            .map(|s| u64::from(s[0]) * u64::from(s[1]) * 4)
            .sum();
        ensure!(
            sizes.len() <= 256 && total <= 192 << 20,
            "sprite atlas too large, split this rule"
        );
        let mut pages: Vec<_> = sizes
            .into_iter()
            .map(|size| Pixels {
                size,
                levels: 1,
                data: vec![0; (size[0] * size[1] * 4) as usize],
            })
            .collect();
        for (src, &region) in images.iter().zip(&regions) {
            extrude(&mut pages[region.page], region, src, pad);
        }
        Ok(Self { pages, regions })
    }
}

impl Assets {
    pub(crate) fn atlas(&self, vfs: &dyn Vfs, index: usize) -> Result<(Atlas, &[String], Recipe)> {
        let plan = self.atlases.get(index).context("invalid atlas index")?;
        if let Some(atlas) = self.ready_atlas(index) {
            return Ok((atlas, &plan.inputs, plan.recipe));
        }
        let mut sources = Vec::new();
        let mut n = 0usize;
        for uri in &plan.inputs {
            let source = Source::open(vfs, uri)?;
            n += source.buffered_len();
            ensure!(n <= 192 << 20, "atlas sources too large, split this rule");
            sources.push(source);
        }
        let ids: Vec<_> = sources.iter().map(|s| s.id).collect();
        let name = format!("sprite atlas ({}, {} images)", plan.inputs[0], ids.len());
        let atlas: Atlas = self
            .store
            .get(
                &name,
                "atlas-v2",
                (plan.padding, plan.limit, plan.recipe),
                &ids,
                || {
                    let mut images = Vec::new();
                    let mut total = 0;
                    for (source, uri) in sources.into_iter().zip(&plan.inputs) {
                        let image = self.load_pixels(vfs, uri, plan.recipe, source)?;
                        total += image.data.len();
                        ensure!(
                            total <= 192 << 20,
                            "decoded sprites too large, split this rule"
                        );
                        images.push(image);
                    }
                    Atlas::pack(&images, plan.padding, plan.limit)
                },
            )
            .with_context(|| name)?;
        ensure!(
            atlas.regions.len() == plan.inputs.len(),
            "atlas region count mismatch"
        );
        Ok((atlas, &plan.inputs, plan.recipe))
    }
}
