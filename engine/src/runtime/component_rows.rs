use crate::ecs::{EntityId, World};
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

struct Group {
    data: Weak<HashMap<u32, Value>>,
    // Include activation through parents, recycled slots and reattached components.
    members: Vec<(EntityId, Option<u64>)>,
    revision: u64,
}

impl ComponentRows {
    /// Each isolated VM supplies its own last-seen revisions. A version only matches
    /// while both the immutable data bucket and its active incarnations still match.
    pub fn changes(&mut self, world: &World, versions: &Value) -> Result<Value> {
        let versions = versions
            .as_object()
            .context("expected component revisions")?;
        ensure!(versions.len() <= 10000, "too many component types");
        let mut changes = serde_json::Map::new();
        for (kind, previous) in versions {
            let previous = previous.as_u64().context("invalid component revision")?;
            let Some(data) = world
                .custom
                .get(kind)
                .filter(|_| world.component_types.contains_key(kind))
            else {
                if previous != 0 {
                    changes.insert(kind.clone(), json!({"revision":0, "rows":[]}));
                }
                continue;
            };
            let instances = world.component_instances.get(kind);
            let mut members: Vec<_> = data
                .keys()
                .filter_map(|&index| {
                    let id = world.allocator.live_id(index)?;
                    world
                        .is_active(&id)
                        .then(|| (id, instances.and_then(|m| m.get(&index)).copied()))
                })
                .collect();
            members.sort_unstable_by_key(|(id, _)| id.index);
            let bucket = Arc::downgrade(data);
            let group = self.groups.entry(kind.clone()).or_insert_with(|| Group {
                data: Weak::new(),
                members: Vec::new(),
                revision: 0,
            });
            if !group.data.ptr_eq(&bucket) || group.members != members {
                self.revision += 1;
                group.data = bucket;
                group.members = members;
                group.revision = self.revision;
            }
            if previous != group.revision {
                let rows: Vec<_> = group
                    .members
                    .iter()
                    .map(|(id, instance)| {
                        json!({
                            "entity_id": id.to_string(), "component_type": kind,
                            "instance_id": instance.map(|n| n.to_string()), "active": true,
                            "data": data[&id.index],
                        })
                    })
                    .collect();
                changes.insert(
                    kind.clone(),
                    json!({"revision":group.revision, "rows":rows}),
                );
            }
        }
        Ok(Value::Object(changes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ecs::register_test_component, schema::Schema};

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
            cache
                .changes(world, &json!({(kind):revision}))
                .expect("read revisions")
        };
        let first = read(&mut cache, &world, &json!(0));
        let rev = &first[kind]["revision"];
        assert_eq!(first[kind]["rows"][0]["data"]["hp"], 3);
        assert_eq!(read(&mut cache, &world, rev), json!({}));
        assert_eq!(read(&mut cache, &world, &json!(0)), first);
        let snapshot = world.clone();
        assert!(world.set_component(&child, kind, json!({"hp":4})));
        let edited = read(&mut cache, &world, rev);
        assert_eq!(edited[kind]["rows"][0]["data"]["hp"], 4);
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
