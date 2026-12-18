use super::manifest::ModManifest;
use std::collections::HashMap;
use std::path::PathBuf;

pub struct LoadedMod {
    pub manifest: ModManifest,
    pub root: PathBuf,
}

pub struct ModRegistry {
    #[cfg(target_arch = "wasm32")]
    pub(crate) web_scripts: HashMap<String, crate::script::ScriptPackage>,
    pub(crate) packs: crate::packing::Catalog,
    pub(crate) review: Option<PathBuf>,
    /// User mods discovered automatically, after explicit Studio/CLI workspaces.
    pub(crate) installed: std::collections::HashSet<PathBuf>,
    pub(crate) capture_patch: Option<(PathBuf, String)>,
    pub(crate) patch_base: Option<Vec<u8>>,
    pub(crate) build_number: Option<u32>,
    pub(crate) game: Option<(String, String)>,
    pub(crate) script_edits: std::collections::BTreeMap<String, super::ScriptEdits>,
    pub(crate) sdks: std::collections::BTreeMap<String, String>,
    pub modifications: Vec<String>,
    mods: Vec<LoadedMod>,
    pub(super) excluded: std::collections::HashSet<String>,
    id_to_index: HashMap<String, usize>,
}

impl ModRegistry {
    pub fn new() -> Self {
        ModRegistry {
            #[cfg(target_arch = "wasm32")]
            web_scripts: Default::default(),
            packs: Default::default(),
            review: None,
            installed: Default::default(),
            game: None,
            build_number: None,
            capture_patch: None,
            patch_base: None,
            script_edits: Default::default(),
            sdks: Default::default(),
            modifications: Vec::new(),
            mods: Vec::new(),
            excluded: Default::default(),
            id_to_index: HashMap::new(),
        }
    }

    pub fn register(&mut self, loaded: LoadedMod) {
        let id = loaded.manifest.meta.id.clone();
        self.excluded.remove(&id);
        let idx = self.mods.len();
        self.mods.push(loaded);
        self.id_to_index.insert(id, idx);
    }

    /// A startup scene follows its owning mod's runtime-side availability.
    pub fn startup_scene(&self) -> anyhow::Result<Option<&str>> {
        let Some(path) = self
            .get("core")
            .and_then(|manifest| manifest.initial_scene.as_deref())
        else {
            return Ok(None);
        };
        let scene = crate::scene::scene_path(path)?;
        if self.excluded.contains(&scene.mod_id) {
            return Ok(None);
        }
        Ok(Some(path))
    }
    pub fn iter(&self) -> impl Iterator<Item = &LoadedMod> {
        self.mods.iter()
    }

    pub fn get(&self, id: &str) -> Option<&ModManifest> {
        self.loaded(id).map(|item| &item.manifest)
    }

    pub(crate) fn loaded(&self, id: &str) -> Option<&LoadedMod> {
        self.id_to_index.get(id).map(|&idx| &self.mods[idx])
    }
}

impl Default for ModRegistry {
    fn default() -> Self {
        Self::new()
    }
}
