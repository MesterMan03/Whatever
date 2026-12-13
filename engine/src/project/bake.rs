use super::{
    Project,
    files::{checked, replace_file},
    resource_uri,
};
use crate::{
    ecs::World,
    lighting::{BakeControl, BakeQuality, BakeReport, BakedVolume, bake_lighting},
    runtime::RuntimeMode,
    scene::{SceneDocument, SceneEntity, validate_references},
    vfs::VfsPath,
};
use anyhow::{Context, Result, ensure};

impl Project {
    /// Bake an authored document without running its scripts. The editor can
    /// pass unsaved changes. Only the generated asset is replaced on disk.
    pub fn bake_lighting(
        &self,
        owner: &str,
        scene: &SceneDocument,
        quality: BakeQuality,
        control: &BakeControl,
    ) -> Result<BakeReport> {
        ensure!(!self.build.packed, "open a source project to bake lighting");
        let (root, manifest) = self
            .manifests()?
            .into_iter()
            .find(|(_, m)| m.meta.id == owner)
            .context("lighting scene must be in an editable project mod")?;
        let mut world = World::new();
        world.allow_missing_components = true;
        scene.instantiate(&mut world)?;
        let mut active = world.light_volumes.iter().filter(|(index, _)| {
            world
                .allocator
                .live_id(**index)
                .is_some_and(|id| world.is_active(&id))
        });
        let (_, volume) = active.next().context("add a Light Volume to the scene")?;
        ensure!(active.next().is_none(), "enable exactly one Light Volume");
        let target = VfsPath::parse(&volume.asset)
            .context("set the light volume asset to mod_id://lighting/name.wlight")?;
        ensure!(
            target.mod_id == owner && target.path.ends_with(".wlight"),
            "write a .wlight asset in the scene's own mod"
        );
        let relative = if manifest.assets.root == "." {
            target.path.clone()
        } else {
            format!(
                "{}/{}",
                manifest.assets.root.trim_end_matches('/'),
                target.path
            )
        };
        ensure!(
            resource_uri(&manifest, &relative).as_deref() == Some(volume.asset.as_str()),
            "the bake output must be a regular asset"
        );
        let path = checked(&root, &relative)?;
        if path.exists() {
            let bytes = std::fs::read(&path)?;
            BakedVolume::payload(&bytes).context("refusing to overwrite an unrelated file")?;
        }
        // All inputs still go through dependency and VFS checks. Omit only
        // the named output asset, which may not exist on a first build.
        fn omit_output(entities: &mut [SceneEntity], uri: &str) {
            for entity in entities {
                if let Some(data) = entity.components.get_mut("core:light_volume")
                    && data["asset"].as_str() == Some(uri)
                {
                    data["asset"] = serde_json::Value::String(String::new());
                }
                omit_output(&mut entity.children, uri);
            }
        }
        let mut input = scene.clone();
        omit_output(&mut input.entities, &volume.asset);
        let (_, vfs) = self.registry(RuntimeMode::Client)?;
        validate_references(&input, &manifest, &vfs, &Default::default())?;
        let report = bake_lighting(&world, &vfs, quality, control)?;
        let bytes = report.volume.encode()?;
        control.check()?;
        std::fs::create_dir_all(path.parent().context("missing lighting folder")?)?;
        let destination = checked(&root, &relative)?;
        replace_file(&destination, &bytes)?;
        Ok(report)
    }
}
