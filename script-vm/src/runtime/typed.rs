//! VM-independent requests for hot paths. No guest pointers leave this module.
use super::{HOST, HostState, MAX_BUFFER, memory, range};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use wasmtime::{Caller, Linker};

pub enum HostRequest {
    Json(Value),
    Sync(Value),
    Columns(Value),
    Commit(Value, Vec<u8>),
    ReadPose {
        entity: String,
        world: bool,
    },
    Pose {
        entity: String,
        field: i32,
        values: [f32; 4],
    },
    Scalar {
        entity: String,
        kind: String,
        instance: u64,
        field: usize,
        value: f64,
    },
    MoveMany(Vec<u8>),
}

pub enum HostReply {
    Json(Value),
    Bytes(Vec<u8>),
}

fn input(caller: &mut Caller<'_, HostState>, ptr: i32, len: i32, limit: usize) -> Result<Vec<u8>> {
    let (ptr, len) = range(ptr, len)?;
    ensure!(len <= limit, "oversized typed argument");
    let end = ptr.checked_add(len).context("offset overflow")?;
    Ok(memory(caller)?
        .data(&*caller)
        .get(ptr..end)
        .context("invalid guest range")?
        .to_vec())
}
fn text(c: &mut Caller<'_, HostState>, p: i32, n: i32) -> Result<String> {
    Ok(String::from_utf8(input(c, p, n, 1024)?)?)
}

// Positive sizes are normal payloads. Negative sizes carry a recoverable error.
// Budget exhaustion always traps just like the JSON ABI.
fn invoke(
    mut c: Caller<'_, HostState>,
    cost: usize,
    prepare: impl FnOnce(&mut Caller<'_, HostState>) -> Result<HostRequest>,
) -> wasmtime::Result<i32> {
    let state = c.data_mut();
    if !state.active || !HOST.is_set() || cost > state.remaining_calls {
        return Err(wasmtime::Error::msg(
            "inactive simulation or host call budget exhausted",
        ));
    }
    state.remaining_calls -= cost;
    let reply = prepare(&mut c).and_then(|op| HOST.with(|callback| callback(op)));
    let (bytes, sign) = match reply {
        Ok(HostReply::Bytes(b)) => (b, 1),
        Ok(HostReply::Json(_)) => return Err(wasmtime::Error::msg("invalid typed response")),
        Err(e) => (format!("engine operation failed: {e:#}").into_bytes(), -1),
    };
    if bytes.len() > MAX_BUFFER {
        return Err(wasmtime::Error::msg("oversized engine response"));
    }
    let size = bytes.len() as i32;
    c.data_mut().response = bytes;
    Ok(sign * size)
}

pub(super) fn link(linker: &mut Linker<HostState>) -> Result<()> {
    linker.func_wrap(
        "whatever",
        "scalar",
        |c: Caller<'_, HostState>,
         ep: i32,
         en: i32,
         kp: i32,
         kn: i32,
         instance: i64,
         field: i32,
         value: f64| {
            invoke(c, 1, |c| {
                Ok(HostRequest::Scalar {
                    entity: text(c, ep, en)?,
                    kind: text(c, kp, kn)?,
                    instance: instance as u64,
                    field: usize::try_from(field)?,
                    value,
                })
            })
        },
    )?;
    linker.func_wrap(
        "whatever",
        "pose",
        |c: Caller<'_, HostState>, p: i32, n: i32, field: i32, x: f32, y: f32, z: f32, w: f32| {
            invoke(c, 1, |c| {
                Ok(HostRequest::Pose {
                    entity: text(c, p, n)?,
                    field,
                    values: [x, y, z, w],
                })
            })
        },
    )?;
    linker.func_wrap(
        "whatever",
        "read_pose",
        |c: Caller<'_, HostState>, p: i32, n: i32, world: i32| {
            invoke(c, 1, |c| {
                Ok(HostRequest::ReadPose {
                    entity: text(c, p, n)?,
                    world: world != 0,
                })
            })
        },
    )?;
    linker.func_wrap(
        "whatever",
        "component_sync",
        |c: Caller<'_, HostState>, p: i32, n: i32| {
            invoke(c, 1, |c| {
                Ok(HostRequest::Sync(serde_json::from_slice(&input(
                    c, p, n, MAX_BUFFER,
                )?)?))
            })
        },
    )?;
    linker.func_wrap(
        "whatever",
        "read_columns",
        |c: Caller<'_, HostState>, p: i32, n: i32| {
            invoke(c, 1, |c| {
                Ok(HostRequest::Columns(serde_json::from_slice(&input(
                    c,
                    p,
                    n,
                    64 * 1024,
                )?)?))
            })
        },
    )?;
    linker.func_wrap(
        "whatever",
        "commit_columns",
        |c: Caller<'_, HostState>, p: i32, n: i32, v: i32, len: i32| {
            let cells = (len.max(0) as usize / 8).max(1);
            invoke(c, cells, |c| {
                ensure!(len % 8 == 0, "invalid numeric column length");
                Ok(HostRequest::Commit(
                    serde_json::from_slice(&input(c, p, n, 64 * 1024)?)?,
                    input(c, v, len, 8 * 100000)?,
                ))
            })
        },
    )?;
    linker.func_wrap(
        "whatever",
        "move_many",
        |c: Caller<'_, HostState>, p: i32, n: i32| {
            let count = (n.max(0) as usize / 20).max(1);
            invoke(c, count, |c| {
                ensure!(n % 20 == 0, "invalid packed movement length");
                Ok(HostRequest::MoveMany(input(c, p, n, 65536 * 20)?))
            })
        },
    )?;
    Ok(())
}
