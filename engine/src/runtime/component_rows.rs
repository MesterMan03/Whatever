//! Active membership and scalar pages for the owner of each scripted type.
//! A missed revision always rebuilds the page. A current reader receives just
//! changed slots. Strings and structured fields stay out of the numeric buffer.
use crate::{
    ecs::{ComponentDefinition, EntityId, World},
    schema::Schema,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};

#[derive(Default)]
pub(super) struct ComponentRows {
    groups: HashMap<String, Group>,
    revision: u64,
}

#[derive(Default)]
struct Group {
    data: Weak<HashMap<u32, Arc<Value>>>,
    members: Vec<(EntityId, Option<u64>)>,
    revision: u64,
    layout: u64,
    columns: Vec<Vec<f64>>,
    other: Vec<Value>,
}

fn scalar(schema: &Schema) -> bool {
    matches!(
        schema,
        Schema::I32 { .. } | Schema::Varint { .. } | Schema::F64 { .. } | Schema::Bool
    )
}

impl Group {
    fn update(
        &mut self,
        world: &World,
        def: &ComponentDefinition,
        previous: u64,
        values: &mut Vec<f64>,
    ) -> Result<Option<Value>> {
        let kind = &def.id;
        let data = world.custom.get(kind);
        let instances = world.component_instances.get(kind);
        let bucket = data.map(Arc::downgrade).unwrap_or_default();
        let same_layout = self.layout == world.script_state.layout;
        if same_layout && previous == self.revision && self.data.ptr_eq(&bucket) {
            return Ok(None);
        }
        let mut members = Vec::new();
        if !same_layout {
            if let Some(data) = data {
                for &idx in data.keys() {
                    if let Some(id) = world.allocator.live_id(idx)
                        && world.is_active(&id)
                    {
                        members.push((id, instances.and_then(|m| m.get(&idx)).copied()));
                    }
                }
            }
            members.sort_unstable_by_key(|(id, _)| id.index);
        }
        let full = previous != self.revision || (!same_layout && members != self.members);
        if !same_layout {
            self.layout = world.script_state.layout;
            self.members = members;
        }
        if !full && self.data.ptr_eq(&bucket) {
            return Ok(None);
        }
        self.data = bucket;
        if full {
            self.columns = def
                .fields
                .iter()
                .filter(|f| scalar(&f.schema))
                .map(|_| Vec::with_capacity(self.members.len()))
                .collect();
            self.other.clear();
        }
        let offset = values.len();
        let mut rows = Vec::new();
        let mut patches = Vec::new();
        // Only synchronized groups have a journal. A restored world or a missed
        // revision uses the full comparison path, including non-scalar fields.
        let dirty = world
            .script_state
            .dirty
            .get(kind)
            .filter(|d| !d.is_empty() && same_layout && !full);
        for (i, (id, instance)) in self.members.iter().enumerate() {
            if dirty.is_some_and(|d| !d.contains(&id.index)) {
                continue;
            }
            let mut column = 0;
            let row = data
                .and_then(|d| d.get(&id.index))
                .context("missing component row")?;
            if full {
                self.other.push(json!({}));
            }
            for field in &def.fields {
                let v = &row[&field.name];
                if scalar(&field.schema) {
                    let n = match v {
                        Value::Bool(b) => f64::from(u8::from(*b)),
                        _ => v.as_f64().context("missing scalar")?,
                    };
                    if full {
                        values.push(n);
                        self.columns[column].push(n);
                    } else if self.columns[column][i].to_bits() != n.to_bits() {
                        self.columns[column][i] = n;
                        values.extend([(i * self.columns.len() + column) as f64, n]);
                    }
                    column += 1;
                } else if full || self.other[i][&field.name] != *v {
                    self.other[i][&field.name] = v.clone();
                    if !full {
                        patches.push(json!([i, field.name, v]));
                    }
                }
            }
            if full {
                rows.push(json!({"entity_id":id.to_string(),"instance_id":instance.map(|n|n.to_string()),"data":self.other[i]}));
            }
        }
        if !full && patches.is_empty() && offset == values.len() {
            return Ok(None);
        }
        let mut meta = json!({"start":offset,"end":values.len()});
        if full {
            meta["rows"] = Value::Array(rows)
        } else if !patches.is_empty() {
            meta["patches"] = Value::Array(patches)
        }
        Ok(Some(meta))
    }
}
impl ComponentRows {
    fn changes(
        &mut self,
        world: &World,
        owner: &str,
        versions: &Value,
        values: &mut Vec<f64>,
    ) -> Result<Value> {
        let versions = versions
            .as_object()
            .context("expected component revisions")?;
        ensure!(versions.len() <= 10000, "too many component types");
        let mut changes = serde_json::Map::new();
        for (kind, previous) in versions {
            let previous = previous.as_u64().context("invalid component revision")?;
            ensure!(
                kind.split_once(':')
                    .is_some_and(|(namespace, _)| namespace == owner),
                "invalid component owner"
            );
            let def = world
                .component_types
                .get(kind)
                .context("unregistered component")?;
            let group = self.groups.entry(kind.clone()).or_default();
            if let Some(mut change) = group.update(world, def, previous, values)? {
                self.revision += 1;
                group.revision = self.revision;
                change["revision"] = json!(self.revision);
                changes.insert(kind.clone(), change);
            }
        }
        Ok(Value::Object(changes))
    }
    pub(super) fn column(
        &self,
        world: &World,
        kind: &str,
        column: usize,
        ids: &[EntityId],
    ) -> Option<&[f64]> {
        let group = self.groups.get(kind)?;
        if group.layout != world.script_state.layout
            || !group.data.ptr_eq(&Arc::downgrade(world.custom.get(kind)?))
            || ids.len() != group.members.len()
            || !ids.iter().eq(group.members.iter().map(|(id, _)| id))
        {
            return None;
        }
        group.columns.get(column).map(Vec::as_slice)
    }
    pub(super) fn packet(
        &mut self,
        world: &mut World,
        owner: &str,
        versions: &Value,
    ) -> Result<Vec<u8>> {
        let mut values = Vec::new();
        let meta = self.changes(world, owner, versions, &mut values)?;
        if let Some(types) = versions.as_object() {
            for kind in types.keys() {
                world
                    .script_state
                    .dirty
                    .entry(kind.clone())
                    .or_default()
                    .clear();
            }
        }
        if meta.as_object().is_some_and(|map| map.is_empty()) {
            return Ok(Vec::new());
        }
        Self::encode(&meta, values)
    }
    pub(super) fn encode(meta: &Value, values: Vec<f64>) -> Result<Vec<u8>> {
        ensure!(values.len() <= 8 * 1024 * 1024, "numeric buffer limit");
        let mut bytes = vec![0; 4];
        serde_json::to_writer(&mut bytes, &meta)?;
        let header = u32::try_from(bytes.len() - 4)?;
        bytes[..4].copy_from_slice(&header.to_le_bytes());
        bytes.reserve(values.len() * 8);
        for value in values {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        Ok(bytes)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ecs::register_test_component, schema::Schema};

    #[test]
    fn scalar_delta_does_not_repeat_other_rows_or_cold_fields() {
        let mut world = World::new();
        let kind = "test:mixed";
        register_test_component(
            &mut world,
            kind,
            &[
                (
                    "label",
                    Schema::String { max_length: None },
                    json!("unchanged"),
                ),
                (
                    "value",
                    Schema::F64 {
                        min: None,
                        max: None,
                    },
                    json!(0.0),
                ),
                ("ok", Schema::Bool, json!(true)),
            ],
        );
        let a = world.create_entity();
        let b = world.create_entity();
        for id in [a, b] {
            assert!(world.set_component(&id, kind, json!({})));
        }
        let mut cache = ComponentRows::default();
        let mut values = Vec::new();
        let versions = json!({(kind):0});
        assert!(cache.packet(&mut world, "wrong", &versions).is_err());
        let first = cache
            .changes(&world, "test", &versions, &mut values)
            .expect("full");
        assert_eq!(values, [0., 1., 0., 1.]);
        assert_eq!(first[kind]["rows"][1]["data"], json!({"label":"unchanged"}));
        values.clear();
        assert!(world.set_component(&b, kind, json!({"value":4.5})));
        let next = cache
            .changes(
                &world,
                "test",
                &json!({(kind):first[kind]["revision"]}),
                &mut values,
            )
            .expect("sparse");
        assert_eq!(values, [2., 4.5]);
        assert!(next[kind].get("rows").is_none() && next[kind].get("patches").is_none());
        values.clear();
        assert!(world.set_component(&a, kind, json!({"label":"new"})));
        let meta = cache
            .changes(
                &world,
                "test",
                &json!({(kind):next[kind]["revision"]}),
                &mut values,
            )
            .expect("string");
        assert_eq!(meta[kind]["patches"], json!([[0, "label", "new"]]));
        assert!(values.is_empty());
    }
    #[test]
    fn revisions_cover_writes_activation_and_reused_slots() {
        let mut world = World::new();
        let kind = "test:health";
        register_test_component(
            &mut world,
            kind,
            &[(
                "hp",
                Schema::I32 {
                    min: None,
                    max: None,
                },
                json!(3),
            )],
        );
        let parent = world.create_entity();
        let child = world.create_entity();
        assert!(world.set_parent(child, Some(parent)));
        assert!(world.set_component(&child, kind, json!({})));
        let mut cache = ComponentRows::default();
        let read = |cache: &mut ComponentRows, world: &World, revision: &Value| {
            let mut numbers = Vec::new();
            let mut meta = cache
                .changes(world, "test", &json!({(kind):revision}), &mut numbers)
                .expect("read revisions");
            if !numbers.is_empty() {
                meta["numbers"] = json!(numbers);
            }
            meta
        };
        let first = read(&mut cache, &world, &json!(0));
        let rev = &first[kind]["revision"];
        assert_eq!(first["numbers"], json!([3.0]));
        assert_eq!(read(&mut cache, &world, rev), json!({}));
        assert_eq!(
            read(&mut cache, &world, &json!(0))["numbers"],
            first["numbers"]
        );
        let current = cache.revision;
        let snapshot = world.clone();
        assert!(world.set_component(&child, kind, json!({"hp":4})));
        let edited = read(&mut cache, &world, &json!(current));
        assert_eq!(edited["numbers"], json!([0.0, 4.0]));
        assert_eq!(snapshot.custom[kind][&child.index]["hp"], 3);
        world.set_enabled(&parent, false);
        let hidden = read(&mut cache, &world, &edited[kind]["revision"]);
        assert_eq!(hidden[kind]["rows"], json!([]));
        world.set_enabled(&parent, true);
        world.destroy_entity(child);
        let next = world.create_entity();
        assert!(world.set_component(&next, kind, json!({})));
        let restored = read(&mut cache, &world, &hidden[kind]["revision"]);
        assert_eq!(restored[kind]["rows"][0]["entity_id"], next.to_string());
        assert_ne!(
            restored[kind]["rows"][0]["instance_id"],
            first[kind]["rows"][0]["instance_id"]
        );
    }
}
