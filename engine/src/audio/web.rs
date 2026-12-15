//! Decode the package's audio once at boot. Only content keys cross back to
//! Web Audio during the synchronous script API calls.
pub use super::types::{AudioMetadata, AudioState, CloseStrategy, LoadOpts};
use anyhow::Result;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = WhateverWeb, js_name = audio)]
    fn audio(op: &str, id: &str, args: &str) -> Result<String, JsValue>;
    #[wasm_bindgen(catch, js_namespace = WhateverWeb, js_name = decodeAudio)]
    fn decode_audio(key: &str, bytes: &[u8]) -> Result<(), JsValue>;
}

fn key(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

fn call<T: DeserializeOwned>(op: &str, id: &str, args: Value) -> Result<T> {
    let reply =
        audio(op, id, &args.to_string()).map_err(|e| anyhow::anyhow!("Web Audio: {e:?}"))?;
    Ok(serde_json::from_str(&reply)?)
}

pub struct AudioManager;
impl AudioManager {
    pub fn new() -> Result<Self> {
        Ok(Self)
    }
    pub fn headless() -> Self {
        Self
    }

    pub(crate) fn prepare(data: &[u8]) -> Result<()> {
        decode_audio(&key(data), data).map_err(|e| anyhow::anyhow!("Web Audio: {e:?}"))
    }

    pub fn load(
        &mut self,
        audio_id: String,
        mod_id: String,
        data: Vec<u8>,
        opts: LoadOpts,
    ) -> Result<AudioMetadata> {
        call("load", &audio_id, json!([mod_id, key(&data), opts]))
    }
    pub fn play(&mut self, id: &str, volume: Option<f32>, speed: Option<f32>) -> Result<u64> {
        call("play", id, json!([volume, speed]))
    }
    pub fn pause(&mut self, id: &str) -> Result<u64> {
        call("pause", id, Value::Null)
    }
    pub fn stop(&mut self, id: &str) {
        let _ = call::<()>("stop", id, Value::Null);
    }
    pub fn seek_to(&mut self, id: &str, ms: u64) -> Result<u64> {
        call("seekTo", id, json!(ms))
    }
    pub fn seek(&mut self, id: &str, ms: i64) -> Result<u64> {
        call("seek", id, json!(ms))
    }
    pub fn set_loop(&mut self, id: &str, enabled: bool) -> Result<()> {
        call("loop", id, json!(enabled))
    }
    pub fn query(&self, id: &str) -> Result<AudioState> {
        call("query", id, Value::Null)
    }
    pub fn poll_finished(&mut self) -> Vec<(String, String)> {
        call("poll", "", Value::Null).unwrap_or_default()
    }
}
