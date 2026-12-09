use crate::{EmbeddedRuntime, SourceCacheKey};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{collections::BTreeMap, ffi::CStr, os::raw::c_char, path::Path, time::Instant};

fn run(root: &Path, local: &Path) -> Result<String> {
    let start = Instant::now();
    let mut vm = EmbeddedRuntime::bundled().context("open Pulley guest")?;
    let vm_ms = start.elapsed().as_millis();
    let entry = "scripts/index.ts";
    let files = BTreeMap::from([(
        entry.into(),
        std::fs::read_to_string(root.join("mods/xbox_probe").join(entry))
            .context("read packaged TypeScript")?,
    )]);
    let key = SourceCacheKey::new("xbox_probe", &files);
    let writable = local.join("script-cache/xbox_probe.wsc");
    let (compiled, cache) = if let Some(value) = key.read(&root.join("seed.wsc")) {
        (value, "bundled cache")
    } else if let Some(value) = key.read(&writable) {
        (value, "local cache")
    } else {
        let value = vm
            .compile("xbox_probe", &files)
            .context("compile TypeScript")?;
        let status = if key.write(&writable, &value).is_ok() {
            "compiled and cached"
        } else {
            "compiled, cache unavailable"
        };
        (value, status)
    };
    let compile_ms = start.elapsed().as_millis() - vm_ms;
    vm.reset("compiler");
    let package = json!({"modules":compiled["modules"],"definitions":compiled["definitions"],"mode":"client","entry":entry});
    let mut observed = None;
    let mut callback = |request: Value| -> Result<Value> {
        let msg = &request["message"];
        ensure!(
            request["op"] == "command" && msg["type"] == "Log",
            "unexpected probe operation: {request}"
        );
        observed = msg["message"].as_str().map(str::to_owned);
        Ok(json!([]))
    };
    vm.scoped(
        "xbox_probe",
        "load_package",
        &package.to_string(),
        &mut callback,
    )?;
    let ready = vm.scoped(
        "xbox_probe",
        "evaluate",
        "if(globalThis.__bootError)throw Error(__bootError);globalThis.__ready",
        &mut callback,
    )?;
    ensure!(ready == true, "mod did not finish loading");
    let observed = observed.context("mod did not send a log message")?;
    Ok(format!(
        "Pulley / {observed}. VM {vm_ms} ms, {cache} {compile_ms} ms, total {} ms",
        start.elapsed().as_millis()
    ))
}

// Called once on a worker. The host owns the NUL-terminated UTF-8 path and output buffer.
#[unsafe(no_mangle)]
unsafe extern "C" fn probe_mod(
    root: *const c_char,
    local: *const c_char,
    out: *mut u8,
    len: usize,
) -> i32 {
    if root.is_null() || local.is_null() || out.is_null() || len == 0 {
        return -1;
    }
    let result = (|| {
        let root = unsafe { CStr::from_ptr(root) }
            .to_str()
            .context("invalid package path")?;
        let local = unsafe { CStr::from_ptr(local) }
            .to_str()
            .context("invalid cache path")?;
        run(Path::new(root), Path::new(local))
    })();
    let (rc, msg) = match result {
        Ok(value) => (0, value),
        Err(e) => (-1, format!("{e:#}")),
    };
    let n = msg.len().min(len - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(msg.as_ptr(), out, n);
        *out.add(n) = 0;
    }
    rc
}
