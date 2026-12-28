//! An atomic localStorage key per file. The game and mod IDs always come
//! from the host, never from a script-supplied path.
use anyhow::{Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch,js_namespace=WhateverWeb,js_name=storage)]
    fn operation(op: &str, key: &str, data: &str) -> Result<String, JsValue>;
}

fn call(
    op: &str,
    game: &crate::mods::GameInfo,
    owner: &str,
    path: &str,
    data: &str,
) -> Result<String> {
    let game = &game.id;
    ensure!(
        crate::sandbox::valid_storage_id(game) && crate::sandbox::valid_storage_id(owner),
        "invalid save owner"
    );
    let path = if op == "list" {
        path.trim_end_matches('/')
    } else {
        path
    };
    if !(op == "list" && path.is_empty()) {
        crate::packing::portable(path)?;
    }
    let key = format!("whatever/{game}/{owner}/{path}");
    operation(op, &key, data).map_err(|e| anyhow::anyhow!("browser storage: {e:?}"))
}
pub(super) fn write(
    game: &crate::mods::GameInfo,
    owner: &str,
    path: &str,
    data: &str,
    _atomic: bool,
) -> Result<()> {
    STANDARD.decode(data)?;
    call("write", game, owner, path, data).map(drop)
}
pub(super) fn write_bytes(
    game: &crate::mods::GameInfo,
    owner: &str,
    path: &str,
    data: &[u8],
    _atomic: bool,
) -> Result<()> {
    call("write", game, owner, path, &STANDARD.encode(data)).map(drop)
}
pub(super) fn read(game: &crate::mods::GameInfo, owner: &str, path: &str) -> Result<String> {
    call("read", game, owner, path, "")
}
pub(super) fn list(
    game: &crate::mods::GameInfo,
    owner: &str,
    path: &str,
    directories: bool,
) -> Result<String> {
    let mut names: Vec<String> = serde_json::from_str(&call(
        "list",
        game,
        owner,
        path,
        if directories { "directories" } else { "" },
    )?)?;
    names.sort_unstable();
    Ok(STANDARD.encode(serde_json::to_vec(&names)?))
}
pub(super) fn delete(game: &crate::mods::GameInfo, owner: &str, path: &str) -> Result<()> {
    call("delete", game, owner, path, "").map(drop)
}
