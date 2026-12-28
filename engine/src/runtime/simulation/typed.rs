use super::{EntityId, HostRequest, RenderCommand, RuntimeMode, ScriptMessage, Simulation};
use crate::ecs::{COMPONENT_MESH_RENDERER, COMPONENT_TRANSFORM, MeshGeometry};
use crate::schema::Schema;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::sync::Arc;

impl Simulation {
    // Components and physics are live after every write. Only the renderer
    // can wait for the final state. One traversal covers overlapping roots,
    // including multiple animation joints and browser catch-up ticks.
    pub(super) fn collect_pose_updates(&mut self) {
        if !self.moved_roots.is_empty() {
            self.render_cmds.extend(RenderCommand::upsert_hierarchy(
                &self.world,
                self.moved_roots.drain(..),
            ));
        }
    }

    pub(super) fn patch_transform(
        &mut self,
        id: EntityId,
        field: i32,
        values: [f32; 4],
    ) -> Result<()> {
        let [x, y, z, _] = values;
        if self.world.is_alive(&id)
            && let Some(pose) = self.world.transforms.get_mut(&id.index)
        {
            match field {
                1 => pose.position = [x, y, z],
                2 => pose.rotation = values,
                3 => pose.scale = [x, y, z],
                _ => anyhow::bail!("invalid transform field"),
            }
            self.world.mark_component(id, COMPONENT_TRANSFORM);
            self.world.mark_hierarchy(id);
            self.physics
                .component_changed(&self.world, id, COMPONENT_TRANSFORM);
            if self.mode == RuntimeMode::Client {
                self.moved_roots.push(id);
            }
            self.changed = true;
        }

        Ok(())
    }
    pub(super) fn typed_call(&mut self, owner: &str, request: HostRequest) -> Result<Vec<u8>> {
        match request {
            HostRequest::Json(_) => anyhow::bail!("unexpected generic operation"),
            HostRequest::GraphicsWrite(request, bytes) => {
                if request["action"] == "setColliderGeometry" {
                    let id = request["entity"]
                        .as_str()
                        .and_then(EntityId::parse)
                        .filter(|id| self.world.is_alive(id))
                        .context("invalid collider entity")?;
                    let vertices = request["vertices"]
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .context("missing vertex count")?;
                    let flags = request["flags"]
                        .as_u64()
                        .and_then(|n| u16::try_from(n).ok())
                        .context("invalid triangle mesh flags")?;
                    self.physics.set_collider_geometry(
                        &mut self.world,
                        id,
                        vertices,
                        flags,
                        &bytes,
                    )?;
                    self.changed = true;
                    return Ok(Vec::new());
                }
                ensure!(
                    self.mode == RuntimeMode::Client,
                    "graphics requires a client"
                );
                if request["action"] == "pollCompute" {
                    let output = self.world.graphics.poll_compute(owner)?;
                    self.changed |= !output.is_empty();
                    return Ok(output);
                }
                if request["action"] == "setMeshGeometry" {
                    let id = request["entity"]
                        .as_str()
                        .and_then(EntityId::parse)
                        .filter(|id| self.world.is_alive(id))
                        .context("invalid mesh entity")?;
                    let count = request["vertices"]
                        .as_u64()
                        .and_then(|n| usize::try_from(n).ok())
                        .context("missing vertex count")?;
                    let double_sided = request["doubleSided"]
                        .as_bool()
                        .context("missing doubleSided")?;
                    let geometry = MeshGeometry::from_packet(count, double_sided, &bytes)
                        .context("invalid indexed mesh geometry")?;
                    self.world
                        .mesh_renderers
                        .get_mut(&id.index)
                        .context("setMeshGeometry requires a mesh renderer")?
                        .geometry = Some(Arc::new(geometry));
                    self.world.mark_component(id, COMPONENT_MESH_RENDERER);
                    self.physics
                        .component_changed(&self.world, id, COMPONENT_MESH_RENDERER);
                    if self.world.transforms.contains_key(&id.index) {
                        self.render_cmds.push(RenderCommand::UpsertMesh {
                            entity_idx: id.index,
                        });
                    }
                } else {
                    self.world.graphics.upload(owner, request, bytes)?;
                }
                self.changed = true;
                return Ok(Vec::new());
            }
            HostRequest::Columns(request) => return self.columns(owner, request),
            HostRequest::Commit(request, bytes) => {
                return self.commit_columns(owner, request, &bytes);
            }
            HostRequest::Sync(versions) => {
                return self
                    .component_rows
                    .packet(&mut self.world, owner, &versions);
            }
            HostRequest::ReadPose { entity, world } => {
                let Some(id) = EntityId::parse(&entity) else {
                    return Ok(Vec::new());
                };
                return read_pose(&mut self.world, id, world);
            }
            HostRequest::Scalar {
                entity,
                kind,
                instance,
                field,
                value,
            } => {
                let id = EntityId::parse(&entity).context("invalid entity handle")?;
                write_scalar(&mut self.world, owner, id, &kind, instance, field, value)?;
                self.changed = true;
                return Ok(Vec::new());
            }
            HostRequest::Pose {
                entity,
                field,
                values,
            } => {
                ensure!(values.iter().all(|v| v.is_finite()), "non-finite transform");
                let [x, y, z, _] = values;
                self.command_count += 1;
                let id = EntityId::parse(&entity);
                // Move can create a missing component or resolve a symbolic
                // handle. Existing transforms use the same path as setters.
                if field == 0 && !id.is_some_and(|id| self.world.transforms.contains_key(&id.index))
                {
                    self.message(
                        owner.to_owned(),
                        ScriptMessage::EntityMove {
                            entity_id: entity,
                            position: [x, y, z],
                        },
                    );
                } else {
                    let id = id.context("invalid entity handle")?;
                    self.patch_transform(id, if field == 0 { 1 } else { field }, values)?;
                }
            }
            HostRequest::MoveMany(bytes) => {
                // Validate the entire batch before making the first mutation.
                for (id, position) in decode_moves(&self.world, &bytes)? {
                    self.command_count += 1;
                    if self.world.transforms.contains_key(&id.index) {
                        let [x, y, z] = position;
                        self.patch_transform(id, 1, [x, y, z, 0.])?;
                        continue;
                    }
                    self.message(
                        owner.to_owned(),
                        ScriptMessage::EntityMove {
                            entity_id: id.to_string(),
                            position,
                        },
                    );
                }
            }
        }
        let messages = self.script_host.take_messages(owner);
        if messages.is_empty() {
            Ok(Vec::new())
        } else {
            Ok(serde_json::to_vec(&messages)?)
        }
    }
}

fn write_scalar(
    world: &mut crate::ecs::World,
    owner: &str,
    id: EntityId,
    kind: &str,
    instance: u64,
    field: usize,
    n: f64,
) -> Result<()> {
    ensure!(
        kind.split_once(':')
            .is_some_and(|(namespace, _)| namespace == owner),
        "invalid component owner"
    );
    ensure!(
        world.is_alive(&id)
            && world
                .component_instances
                .get(kind)
                .and_then(|m| m.get(&id.index))
                == Some(&instance),
        "component handle is stale"
    );
    let field = world
        .component_types
        .get(kind)
        .and_then(|d| d.fields.get(field))
        .context("invalid field")?;
    let value = normalize_number(&field.schema, n)?;
    assign_scalar(world, id, kind, &field.name.clone(), value)
}

pub(super) fn normalize_number(schema: &Schema, n: f64) -> Result<Value> {
    let value = match *schema {
        Schema::Bool if n == 0.0 || n == 1.0 => Value::Bool(n != 0.0),
        Schema::I32 { .. } | Schema::Varint { .. }
            if n.fract() == 0.0 && n >= i32::MIN as f64 && n <= i32::MAX as f64 =>
        {
            json!(n as i32)
        }
        Schema::F64 { .. } if n.is_finite() => json!(n),
        _ => anyhow::bail!("invalid scalar value"),
    };
    schema.normalize(&value)
}

pub(super) fn assign_scalar(
    world: &mut crate::ecs::World,
    id: EntityId,
    kind: &str,
    name: &str,
    value: Value,
) -> Result<()> {
    let bucket = world
        .custom
        .get_mut(kind)
        .context("component unavailable")?;
    let slot = Arc::make_mut(bucket)
        .get_mut(&id.index)
        .and_then(|row| Arc::make_mut(row).get_mut(name))
        .context("missing component field")?;
    *slot = value;
    world.mark_component(id, kind);
    Ok(())
}

fn read_pose(world: &mut crate::ecs::World, id: EntityId, absolute: bool) -> Result<Vec<u8>> {
    if !world.is_alive(&id) {
        return Ok(Vec::new());
    }
    let pose = if absolute {
        world.script_world_pose(id)
    } else {
        world.transforms.get(&id.index).cloned()
    };
    let Some(pose) = pose else {
        return Ok(Vec::new());
    };
    let mut bytes = Vec::with_capacity(64);
    let instance = if absolute {
        0
    } else {
        world
            .component_instances
            .get(COMPONENT_TRANSFORM)
            .and_then(|m| m.get(&id.index))
            .copied()
            .unwrap_or_default()
    };
    bytes.extend_from_slice(&instance.to_le_bytes());
    for v in pose
        .position
        .into_iter()
        .chain(pose.rotation)
        .chain(pose.scale)
    {
        ensure!(v.is_finite(), "non-finite transform");
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    if absolute {
        let mut cursor = Some(id);
        let mut left = world.allocator.len();
        while let Some(e) = cursor {
            ensure!(left > 0, "cyclic hierarchy");
            left -= 1;
            bytes.extend_from_slice(&e.index.to_le_bytes());
            bytes.extend_from_slice(&e.generation.to_le_bytes());
            cursor = world.get_parent(&e);
        }
    }
    Ok(bytes)
}

fn decode_moves(world: &crate::ecs::World, bytes: &[u8]) -> Result<Vec<(EntityId, [f32; 3])>> {
    let (moves, remainder) = bytes.as_chunks::<20>();
    ensure!(
        remainder.is_empty() && moves.len() <= 65536,
        "invalid packed movement length"
    );
    moves
        .iter()
        .map(|b| {
            let id = EntityId {
                index: u32::from_le_bytes(b[..4].try_into()?),
                generation: u32::from_le_bytes(b[4..8].try_into()?),
            };
            let position = [
                f32::from_le_bytes(b[8..12].try_into()?),
                f32::from_le_bytes(b[12..16].try_into()?),
                f32::from_le_bytes(b[16..20].try_into()?),
            ];
            ensure!(world.is_alive(&id), "stale entity in movement batch");
            ensure!(
                position.iter().all(|v| v.is_finite()),
                "non-finite position"
            );
            Ok((id, position))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::{World, register_test_component};
    #[test]
    fn scalar_path_checks_owner_bounds_type_and_incarnation() {
        let mut world = World::new();
        let kind = "mod:Stats";
        register_test_component(
            &mut world,
            kind,
            &[
                (
                    "hp",
                    Schema::I32 {
                        min: Some(0.),
                        max: Some(10.),
                    },
                    json!(2),
                ),
                ("enabled", Schema::Bool, json!(true)),
                ("label", Schema::String { max_length: None }, json!("a")),
            ],
        );
        let entity = world.create_entity();
        assert!(world.set_component(&entity, kind, json!({})));
        let instance = world.component_instances[kind][&entity.index];
        let before = world.clone();
        let mut patch =
            |owner: &str, i, n| write_scalar(&mut world, owner, entity, kind, instance, i, n);
        assert!(patch("other", 0, 4.).is_err());
        for (i, n) in [(0, 11.), (0, 0.5), (1, 3.), (2, 0.), (3, 1.), (0, f64::NAN)] {
            assert!(patch("mod", i, n).is_err());
        }
        patch("mod", 0, 4.).expect("set hp");
        patch("mod", 1, 0.).expect("set bool");
        assert_eq!(before.custom[kind][&entity.index]["hp"], 2);
        assert_eq!(
            *world.custom[kind][&entity.index],
            json!({"hp":4,"enabled":false,"label":"a"})
        );
        assert!(world.remove_component(&entity, kind));
        assert!(world.set_component(&entity, kind, json!({})));
        assert!(write_scalar(&mut world, "mod", entity, kind, instance, 0, 9.).is_err());
    }
    #[test]
    fn movement_batch_checks_shape_handles_and_coordinates() {
        let mut world = World::new();
        let id = world.create_entity();
        let mut row = Vec::new();
        for word in [
            id.index,
            id.generation,
            1f32.to_bits(),
            2f32.to_bits(),
            3f32.to_bits(),
        ] {
            row.extend_from_slice(&word.to_le_bytes());
        }
        assert_eq!(
            decode_moves(&world, &row).expect("row"),
            [(id, [1., 2., 3.])]
        );
        assert!(decode_moves(&world, &row[..19]).is_err());
        assert!(decode_moves(&world, &row.repeat(65537)).is_err());
        let mut nan = row.clone();
        nan[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode_moves(&world, &nan).is_err());
        world.destroy_entity(id);
        world.create_entity();
        assert!(decode_moves(&world, &row).is_err());
    }
}
