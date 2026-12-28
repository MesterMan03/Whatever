use super::{SceneDocument, SceneEntity};
use crate::{
    ecs::ComponentDefinition,
    mods::ModManifest,
    schema::Schema,
    vfs::{Vfs, VfsPath},
};
use anyhow::{Context, ensure};
use serde_json::Value;
use std::collections::BTreeMap;

/// Scene dependencies are explicit and direct, independent of other loaded mods.
pub fn allows_namespace(owner: &ModManifest, target: &str) -> bool {
    target == owner.meta.id || owner.dependencies.contains_key(target)
}

fn native_assets(kind: &str) -> &'static [&'static str] {
    match kind {
        "core:light_volume" => &["asset"],
        "core:camera" => &["post_shader"],
        "core:mesh_renderer" => &["mesh", "shader", "texture"],
        "core:sprite_renderer" => &["texture", "shader"],
        "core:text_renderer" => &["font", "shader"],
        _ => &[],
    }
}

/// Update typed asset fields, preserving ordinary strings, names and tags.
pub fn rewrite_asset_references(
    scene: &mut SceneDocument,
    definitions: &BTreeMap<String, ComponentDefinition>,
    old: &str,
    new: &str,
) {
    fn replace(value: &mut Value, old: &str, new: &str) {
        if let Some(text) = value.as_str() {
            let replacement = if text == old {
                Some(new.to_owned())
            } else {
                text.strip_prefix(&format!("{old}/"))
                    .map(|tail| format!("{new}/{tail}"))
            };
            if let Some(text) = replacement {
                *value = Value::String(text);
            }
        }
    }
    fn typed(schema: &Schema, value: &mut Value, old: &str, new: &str) {
        match schema {
            Schema::Asset => replace(value, old, new),
            Schema::Optional { inner } | Schema::Nullable { inner } => {
                typed(inner, value, old, new)
            }
            Schema::Array { element, .. } => {
                if let Some(items) = value.as_array_mut() {
                    for item in items {
                        typed(element, item, old, new);
                    }
                }
            }
            Schema::Tuple { elements } => {
                if let Some(items) = value.as_array_mut() {
                    for (schema, item) in elements.iter().zip(items) {
                        typed(schema, item, old, new);
                    }
                }
            }
            Schema::Struct { fields } => {
                if let Some(values) = value.as_object_mut() {
                    for field in fields {
                        if let Some(value) = values.get_mut(&field.name) {
                            typed(&field.schema, value, old, new);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    fn walk(
        entities: &mut [SceneEntity],
        definitions: &BTreeMap<String, ComponentDefinition>,
        old: &str,
        new: &str,
    ) {
        for entity in entities {
            for (kind, data) in &mut entity.components {
                if let Some(object) = data.as_object_mut() {
                    for field in native_assets(kind) {
                        if let Some(value) = object.get_mut(*field) {
                            replace(value, old, new);
                        }
                    }
                    if let Some(definition) = definitions.get(kind) {
                        for field in &definition.fields {
                            if let Some(value) = object.get_mut(&field.name) {
                                typed(&field.schema, value, old, new);
                            }
                        }
                    }
                }
            }
            walk(&mut entity.children, definitions, old, new);
        }
    }
    walk(&mut scene.entities, definitions, old, new);
}

pub fn validate_asset(owner: &ModManifest, value: &str, vfs: &dyn Vfs) -> anyhow::Result<()> {
    if value.is_empty() {
        return Ok(());
    }
    let path = VfsPath::parse(value).context("expected an asset VFS path")?;
    ensure!(
        allows_namespace(owner, &path.mod_id),
        "mod '{}' must declare a dependency on '{}' to reference '{value}'",
        owner.meta.id,
        path.mod_id
    );
    ensure!(vfs.exists(&path), "missing asset '{value}'");
    Ok(())
}

// A large scene can use the same material thousands of times. Each disk
// lookup walks the sandboxed path. Share successful checks only within a
// single document/owner pair, so hot reload and different mods revalidate.
struct AssetChecks<'a> {
    owner: &'a ModManifest,
    vfs: &'a dyn Vfs,
    checked: std::collections::HashSet<String>,
    shaders: BTreeMap<String, (bool, bool)>,
    native_checked: bool,
}

impl AssetChecks<'_> {
    fn binding(&mut self, kind: &str, data: &Value) -> anyhow::Result<()> {
        // Headless registries never plan rendering work.
        if self.vfs.cooking().is_none()
            || !matches!(kind, "core:mesh_renderer" | "core:sprite_renderer")
        {
            return Ok(());
        }
        let Some(shader) = data["shader"].as_str().filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        let (array, atlas) = if let Some(&flags) = self.shaders.get(shader) {
            flags
        } else {
            let bytes = self
                .vfs
                .read(&VfsPath::parse(shader).context("invalid shader path")?)?;
            let flags = (
                crate::cooking::uses_array(&bytes),
                crate::cooking::uses_atlas(&bytes),
            );
            self.shaders.insert(shader.into(), flags);
            flags
        };
        let texture = data["texture"].as_str();
        if kind == "core:mesh_renderer" {
            ensure!(!atlas, "shader '{shader}' is marked for sprite atlases");
            ensure!(
                !array || data["cameraFeed"].is_null(),
                "camera feeds require a 2D material"
            );
            crate::cooking::resolve_material(self.vfs, texture, shader, array)?;
        } else {
            crate::cooking::validate_sprite(self.vfs, texture, shader, array)?;
        }
        Ok(())
    }

    fn validate(&mut self, value: &str) -> anyhow::Result<()> {
        if !self.checked.contains(value) {
            validate_asset(self.owner, value, self.vfs)?;
            self.checked.insert(value.to_owned());
        }
        Ok(())
    }
}

fn schema_assets(
    schema: &Schema,
    value: &Value,
    assets: &mut AssetChecks<'_>,
) -> anyhow::Result<()> {
    match schema {
        Schema::Component { component_type } => {
            let (namespace, _) = component_type
                .split_once(':')
                .context("invalid component reference type")?;
            ensure!(
                allows_namespace(assets.owner, namespace),
                "component reference requires a direct dependency on '{namespace}'"
            );
        }
        Schema::Asset => {
            if let Some(path) = value.as_str() {
                assets.validate(path)?;
            }
        }
        Schema::Optional { inner } | Schema::Nullable { inner } if !value.is_null() => {
            schema_assets(inner, value, assets)?
        }
        Schema::Array { element, .. } => {
            if let Some(items) = value.as_array() {
                for item in items {
                    schema_assets(element, item, assets)?;
                }
            }
        }
        Schema::Tuple { elements } => {
            if let Some(items) = value.as_array() {
                for (schema, item) in elements.iter().zip(items) {
                    schema_assets(schema, item, assets)?;
                }
            }
        }
        Schema::Struct { fields } => {
            for field in fields {
                schema_assets(&field.schema, &value[&field.name], assets)
                    .with_context(|| field.name.clone())?;
            }
        }
        _ => {}
    }
    Ok(())
}

pub fn validate_references(
    scene: &SceneDocument,
    owner: &ModManifest,
    vfs: &dyn Vfs,
    definitions: &BTreeMap<String, ComponentDefinition>,
) -> anyhow::Result<()> {
    validate_fields(scene, owner, vfs, definitions, false)
}

// Prepared scene documents are immutable and their native references were
// checked against this registry at startup. Script-defined asset fields still
// require the component schemas registered by the current world.
pub(super) fn validate_fields(
    scene: &SceneDocument,
    owner: &ModManifest,
    vfs: &dyn Vfs,
    definitions: &BTreeMap<String, ComponentDefinition>,
    native_checked: bool,
) -> anyhow::Result<()> {
    fn walk(
        entities: &[SceneEntity],
        owner: &ModManifest,
        assets: &mut AssetChecks<'_>,
        definitions: &BTreeMap<String, ComponentDefinition>,
    ) -> anyhow::Result<()> {
        for entity in entities {
            for (kind, data) in &entity.components {
                let check = (|| -> anyhow::Result<()> {
                    if !crate::ecs::is_native_component(kind) {
                        let (namespace, _) = kind
                            .split_once(':')
                            .context("component needs a namespace")?;
                        ensure!(
                            allows_namespace(owner, namespace),
                            "mod '{}' must declare a dependency on '{namespace}' to use component '{kind}'",
                            owner.meta.id
                        );
                    }
                    if let Some(definition) = definitions.get(kind) {
                        for field in &definition.fields {
                            schema_assets(
                                &field.schema,
                                data.get(&field.name).unwrap_or(&field.default),
                                assets,
                            )?;
                        }
                    }
                    if assets.native_checked {
                        return Ok(());
                    }
                    let fields = native_assets(kind);
                    for field in fields {
                        if let Some(path) = data[*field].as_str() {
                            assets
                                .validate(path)
                                .with_context(|| format!("field '{field}'"))?;
                        }
                    }
                    assets.binding(kind, data)
                })();
                check.with_context(|| {
                    format!(
                        "entity '{}' component '{kind}'",
                        entity.script_id.as_deref().unwrap_or(&entity.name)
                    )
                })?;
            }
            walk(&entity.children, owner, assets, definitions)?;
        }
        Ok(())
    }
    let mut assets = AssetChecks {
        owner,
        vfs,
        checked: Default::default(),
        shaders: Default::default(),
        native_checked,
    };
    walk(&scene.entities, owner, &mut assets, definitions)
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::vfs::VfsError;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn repeated_assets_are_checked_once_per_document_and_rechecked_on_reload() -> anyhow::Result<()>
    {
        struct Files(AtomicUsize);
        impl Vfs for Files {
            fn read(&self, p: &VfsPath) -> Result<Vec<u8>, VfsError> {
                Err(VfsError::NotFound(p.as_string()))
            }
            fn exists(&self, _: &VfsPath) -> bool {
                self.0.fetch_add(1, Ordering::Relaxed) < 2
            }
            fn list(&self, _: &str, _: &str) -> Result<Vec<String>, VfsError> {
                Ok(Vec::new())
            }
        }
        let files = Files(AtomicUsize::new(0));
        let owner: ModManifest = toml::from_str("[mod]\nid='art'\nname='Art'\nversion='0.1.0'\n")?;
        let mut mesh = SceneEntity::default();
        mesh.components.insert(
            "core:mesh_renderer".into(),
            serde_json::json!({
                "mesh":"art://model.glb","shader":"art://material.wgsl"
            }),
        );
        let mut group = mesh.clone();
        group.children = vec![mesh; 256];
        let scene = SceneDocument {
            version: 1,
            entities: vec![group],
        };
        let definitions = Default::default();
        validate_references(&scene, &owner, &files, &definitions)?;
        assert_eq!(files.0.load(Ordering::Relaxed), 2);
        assert!(validate_references(&scene, &owner, &files, &definitions).is_err());
        assert_eq!(files.0.load(Ordering::Relaxed), 3);
        Ok(())
    }
}
