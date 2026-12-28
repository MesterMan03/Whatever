//! One-shot handoff from the startup workers to the first consumer.
//! Only the immutable player load fills this queue. The editor and CLI always
//! consult the current VFS. Products beyond the budget stay in the disk cache.
use super::{Assets, Pixels, Recipe, atlas::Atlas};
use crate::renderer::CpuMesh;
use std::collections::BTreeMap;

const LIMIT: usize = if cfg!(any(
    target_arch = "wasm32",
    target_os = "android",
    target_os = "ios",
    target_vendor = "uwp"
)) {
    32 << 20
} else {
    128 << 20
};

#[derive(Default)]
pub(super) struct Ready {
    admitted: usize,
    images: BTreeMap<(String, Recipe), Pixels>,
    pages: BTreeMap<usize, Atlas>,
    meshes: BTreeMap<(String, Option<String>), CpuMesh>,
}

impl Ready {
    // All producers finish before the first frame. Never recycle capacity
    // during the load, so concurrent jobs cannot exceed the batch budget.
    fn admit(&mut self, cost: usize) -> bool {
        if cost > LIMIT - self.admitted {
            return false;
        }
        self.admitted += cost;
        true
    }
    pub(super) fn image(&mut self, uri: &str, recipe: Recipe, pixels: Pixels) {
        if self.admit(pixels.data.capacity()) {
            self.images.insert((uri.into(), recipe), pixels);
        }
    }
    pub(super) fn atlas(&mut self, index: usize, atlas: Atlas) {
        let cost = atlas.pages.iter().map(|p| p.data.capacity()).sum::<usize>()
            + size_of_val(atlas.regions.as_slice());
        if self.admit(cost) {
            self.pages.insert(index, atlas);
        }
    }
    pub(super) fn mesh(&mut self, uri: &str, scene: Option<&str>, mesh: CpuMesh) {
        if self.admit(mesh.resident_bytes()) {
            self.meshes
                .insert((uri.into(), scene.map(str::to_owned)), mesh);
        }
    }
}

impl Assets {
    pub(super) fn ready_pixels(&self, uri: &str, recipe: Recipe) -> Option<Pixels> {
        let mut ready = self.ready.lock().ok()?;
        if ready.images.is_empty() {
            return None;
        }
        ready.images.remove(&(uri.into(), recipe))
    }
    pub(super) fn ready_atlas(&self, index: usize) -> Option<Atlas> {
        self.ready.lock().ok()?.pages.remove(&index)
    }
    pub(crate) fn ready_mesh(&self, uri: &str, scene: Option<&str>) -> Option<CpuMesh> {
        let mut ready = self.ready.lock().ok()?;
        if ready.meshes.is_empty() {
            return None;
        }
        ready.meshes.remove(&(uri.into(), scene.map(str::to_owned)))
    }
}
