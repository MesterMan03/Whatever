//! The browser instantiates the same engine-owned QuickJS module per mod.
//! Guest memory never aliases the engine heap. The JS adapter checks the
//! buffer ranges and accounts for typed calls before crossing this boundary.
use super::{
    EmbeddedLimits, EmbeddedRuntime, HOST, HostReply, HostRequest, HostResponse, MAX_BUFFER,
    valid_mod_id,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

pub(super) struct Guest {
    run: js_sys::Function,
    faulted: bool,
}

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = WhateverWeb, js_name = createGuest)]
    fn create_guest() -> Result<js_sys::Function, JsValue>;
}

fn javascript_error(v: JsValue) -> anyhow::Error {
    anyhow::anyhow!(
        "{}",
        js_sys::JsString::from(v.clone())
            .as_string()
            .or_else(|| js_sys::Reflect::get(&v, &"message".into())
                .ok()?
                .as_string())
            .unwrap_or_else(|| format!("{v:?}"))
    )
}

impl EmbeddedRuntime {
    pub fn bundled() -> Result<Self> {
        Ok(Self {
            guests: Default::default(),
            limits: EmbeddedLimits::default(),
        })
    }

    pub(super) fn execute(&mut self, id: &str, export: &str, source: &str) -> Result<Value> {
        ensure!(
            valid_mod_id(id) && source.len() <= MAX_BUFFER,
            "invalid script input"
        );
        if !self.guests.contains_key(id) {
            let run = create_guest().map_err(javascript_error)?;
            self.guests.insert(
                id.to_owned(),
                Guest {
                    run,
                    faulted: false,
                },
            );
        }
        let guest = self.guests.get_mut(id).context("missing web VM")?;
        ensure!(!guest.faulted, "mod is faulted");
        let result = guest
            .run
            .call3(
                &JsValue::UNDEFINED,
                &export.into(),
                &source.into(),
                &(self.limits.calls_per_turn as u32).into(),
            )
            .map_err(javascript_error)
            .and_then(|v| {
                Ok(serde_json::from_str(
                    &v.as_string().context("missing VM response")?,
                )?)
            });
        guest.faulted = result.is_err();
        result
    }
}

fn dispatch(request: HostRequest) -> Result<HostReply> {
    ensure!(HOST.is_set(), "inactive simulation");
    HOST.with(|callback| callback(request))
}

#[wasm_bindgen(js_name = webHostJson)]
pub fn web_host_json(bytes: &[u8], now: f64, size: u32) -> Result<Vec<u8>, JsError> {
    let op: Value = serde_json::from_slice(bytes)?;
    let result = match op["op"].as_str() {
        Some("clock") => Ok(HostReply::Json(json!(now))),
        Some("memory") => Ok(HostReply::Json(
            json!({"backend":"wasm","linearMemoryBytes":size,
            "heapUsedBytes":null,"heapCapacityBytes":null,"heap_used":size,"rss":size}),
        )),
        _ => dispatch(HostRequest::Json(op)),
    };
    let value = match result {
        Ok(HostReply::Json(value)) => HostResponse::Value(value),
        Ok(_) => return Err(JsError::new("invalid JSON response")),
        Err(e) => HostResponse::Error(format!("{e:#}")),
    };
    Ok(serde_json::to_vec(&value)?)
}

fn typed(request: HostRequest) -> Result<Vec<u8>, JsError> {
    match dispatch(request).map_err(|e| JsError::new(&format!("{e:#}")))? {
        HostReply::Bytes(data) => Ok(data),
        _ => Err(JsError::new("invalid typed response")),
    }
}

#[wasm_bindgen(js_name = webHostData)]
pub fn web_host_data(kind: u8, request: &[u8], data: &[u8]) -> Result<Vec<u8>, JsError> {
    typed(match kind {
        0 => HostRequest::Sync(serde_json::from_slice(request)?),
        1 => HostRequest::Columns(serde_json::from_slice(request)?),
        2 if data.len().is_multiple_of(8) => {
            HostRequest::Commit(serde_json::from_slice(request)?, data.to_vec())
        }
        3 if data.len().is_multiple_of(20) => HostRequest::MoveMany(data.to_vec()),
        4 if data.len() <= 32 << 20 && request.len() <= 1024 => {
            HostRequest::GraphicsWrite(serde_json::from_slice(request)?, data.to_vec())
        }
        _ => return Err(JsError::new("invalid typed request")),
    })
}

#[wasm_bindgen(js_name = webHostPose)]
pub fn web_host_pose(
    entity: String,
    read: bool,
    field: i32,
    x: f32,
    y: f32,
    z: f32,
    w: f32,
) -> Result<Vec<u8>, JsError> {
    typed(if read {
        HostRequest::ReadPose {
            entity,
            world: field != 0,
        }
    } else {
        HostRequest::Pose {
            entity,
            field,
            values: [x, y, z, w],
        }
    })
}

#[wasm_bindgen(js_name = webHostScalar)]
pub fn web_host_scalar(
    entity: String,
    kind: String,
    instance: u64,
    field: usize,
    value: f64,
) -> Result<Vec<u8>, JsError> {
    typed(HostRequest::Scalar {
        entity,
        kind,
        instance,
        field,
        value,
    })
}
