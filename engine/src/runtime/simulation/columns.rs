//! Packed, ordered queries. Only the native world chooses row identities and
//! field layouts. Script buffers contain numbers, never addresses or row IDs.
use super::{EntityId, Simulation, typed};
use crate::{
    ecs::{COMPONENT_TRANSFORM, World},
    runtime::component_rows::ComponentRows,
    schema::Schema,
};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    kinds: Vec<String>,
    #[serde(default)]
    fields: Vec<(String, String)>,
    #[serde(default)]
    live: bool,
    #[serde(default)]
    layout: String,
    #[serde(default)]
    poses: String,
    #[serde(default)]
    values: String,
}
enum Field<'a> {
    Position(usize),
    Scalar {
        kind: &'a str,
        name: &'a str,
        schema: &'a Schema,
        column: usize,
    },
}
fn scalar(schema: &Schema) -> bool {
    matches!(
        schema,
        Schema::I32 { .. } | Schema::Varint { .. } | Schema::F64 { .. } | Schema::Bool
    )
}
impl Request {
    fn validate<'a>(&'a self, world: &'a World, owner: &str) -> Result<Vec<Field<'a>>> {
        ensure!(
            (1..=64).contains(&self.kinds.len()) && self.fields.len() <= 64,
            "invalid column count"
        );
        ensure!(
            self.live == self.fields.is_empty(),
            "expected numeric fields or a live query"
        );
        for kind in &self.kinds {
            ensure!(
                kind == COMPONENT_TRANSFORM
                    || (kind.split_once(':').is_some_and(|(ns, _)| ns == owner)
                        && world.component_types.contains_key(kind)),
                "unavailable component type"
            );
        }
        let mut fields = Vec::new();
        for (i, (kind, name)) in self.fields.iter().enumerate() {
            ensure!(
                self.kinds.contains(kind) && !self.fields[..i].contains(&self.fields[i]),
                "invalid or repeated field"
            );
            if kind == COMPONENT_TRANSFORM {
                let axis = match name.as_str() {
                    "x" => 0,
                    "y" => 1,
                    "z" => 2,
                    _ => anyhow::bail!("expected x, y or z"),
                };
                fields.push(Field::Position(axis));
            } else {
                let def = &world.component_types[kind];
                let (column, f) = def
                    .fields
                    .iter()
                    .filter(|f| scalar(&f.schema))
                    .enumerate()
                    .find(|(_, f)| &f.name == name)
                    .context("expected a scalar field")?;
                fields.push(Field::Scalar {
                    kind,
                    name,
                    schema: &f.schema,
                    column,
                });
            }
        }
        Ok(fields)
    }
    fn ids(&self, world: &World) -> Vec<EntityId> {
        world.query_ids(&self.kinds.iter().map(String::as_str).collect::<Vec<_>>())
    }
    fn transforms(&self) -> bool {
        self.kinds.iter().any(|s| s == COMPONENT_TRANSFORM)
    }
}

impl Simulation {
    pub(super) fn columns(&self, owner: &str, request: Value) -> Result<Vec<u8>> {
        let req: Request = serde_json::from_value(request)?;
        let w = &self.world;
        let fields = req.validate(w, owner)?;
        let layout = w.script_state.layout.to_string();
        let poses = w.script_state.poses.to_string();
        let include_pose = req.transforms();
        if req.live && layout == req.layout && (!include_pose || req.poses == poses) {
            return Ok(Vec::new());
        }
        let ids = req.ids(w);
        let mut meta =
            json!({"layout":layout,"poses":poses,"values":w.script_state.values.to_string()});
        if req.layout != layout {
            meta["ids"] = json!(ids.iter().map(ToString::to_string).collect::<Vec<_>>());
            if req.live && include_pose {
                let instances = w.component_instances.get(COMPONENT_TRANSFORM);
                meta["instances"] = json!(
                    ids.iter()
                        .map(|id| instances.and_then(|m| m.get(&id.index)).map(u64::to_string))
                        .collect::<Vec<_>>()
                );
            }
        }
        let mut out = Vec::new();
        if req.live && include_pose {
            ensure!(ids.len() <= 800_000, "pose buffer limit");
            out.reserve(10 * ids.len());
            for id in &ids {
                let t = &w.transforms[&id.index];
                out.extend(
                    t.position
                        .into_iter()
                        .chain(t.rotation)
                        .chain(t.scale)
                        .map(f64::from),
                );
            }
        } else {
            ensure!(
                ids.len().saturating_mul(fields.len()) <= 100_000,
                "column query exceeds 100000 cells"
            );
            for field in fields {
                match field {
                    Field::Position(axis) => out.extend(
                        ids.iter()
                            .map(|id| w.transforms[&id.index].position[axis] as f64),
                    ),
                    Field::Scalar {
                        kind, name, column, ..
                    } => {
                        if let Some(data) = self.component_rows.column(w, kind, column, &ids) {
                            out.extend_from_slice(data);
                        } else {
                            let bucket = &w.custom.get(kind);
                            for id in &ids {
                                let field = bucket
                                    .and_then(|m| m.get(&id.index))
                                    .and_then(|row| row.get(name))
                                    .context("missing component value")?;
                                out.push(match field {
                                    Value::Bool(v) => f64::from(u8::from(*v)),
                                    _ => field.as_f64().context("missing scalar")?,
                                });
                            }
                        }
                    }
                }
            }
        }
        ensure!(out.iter().all(|n| n.is_finite()), "non-finite query result");
        ComponentRows::encode(&meta, out)
    }

    pub(super) fn commit_columns(
        &mut self,
        owner: &str,
        request: Value,
        bytes: &[u8],
    ) -> Result<Vec<u8>> {
        let req: Request = serde_json::from_value(request)?;
        let w = &self.world;
        ensure!(
            !req.live
                && req.layout == w.script_state.layout.to_string()
                && (!req.transforms() || req.poses == w.script_state.poses.to_string())
                && (req.kinds.iter().all(|k| k == COMPONENT_TRANSFORM)
                    || req.values == w.script_state.values.to_string()),
            "stale column batch, read it again"
        );
        let fields = req.validate(w, owner)?;
        let ids = req.ids(w);
        ensure!(
            bytes.len() <= 800_000 && bytes.len() == ids.len() * fields.len() * 8,
            "invalid column buffer"
        );
        let mut edits = Vec::new();
        let mut positions = vec![None; ids.len()];
        let mut input = bytes.chunks_exact(8);
        // No mutations until the entire buffer, including the last field, is valid.
        for (field_index, field) in fields.into_iter().enumerate() {
            for (row, &id) in ids.iter().enumerate() {
                let n = f64::from_le_bytes(input.next().context("missing field")?.try_into()?);
                match field {
                    Field::Position(axis) => {
                        ensure!((n as f32).is_finite(), "non-finite position");
                        let old = w.transforms[&id.index].position;
                        if old[axis] != n as f32 {
                            positions[row].get_or_insert(old)[axis] = n as f32;
                        }
                    }
                    Field::Scalar {
                        kind, name, schema, ..
                    } => {
                        let next = typed::normalize_number(schema, n)?;
                        let old = w.custom[kind][&id.index]
                            .get(name)
                            .context("missing component value")?;
                        if &next != old {
                            edits.push((id, field_index, next));
                        }
                    }
                }
            }
        }
        for (id, field_index, value) in edits {
            let (kind, name) = &req.fields[field_index];
            typed::assign_scalar(&mut self.world, id, kind, name, value)?;
            self.changed = true;
        }
        for (id, position) in ids.into_iter().zip(positions) {
            if let Some(position) = position {
                self.patch_transform(id, 1, [position[0], position[1], position[2], 0.])?;
                self.command_count += 1;
            }
        }
        Ok(Vec::new())
    }
}
