//! Trusted macOS, iOS, Windows, Xbox and Android backend. Each mod owns a separate JSC context
//! group. Orchestra workers own separate groups and cannot access live services.
mod api;
use super::{HOST, HostReply, HostRequest, HostResponse, MAX_BUFFER};
use anyhow::{Context, Result, ensure};
use api::{Api, ContextRef, Ref};
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    ptr::null_mut,
    time::Instant,
};

#[cfg(target_os = "android")]
const BOOTSTRAP: &str = include_str!("../../../runtime/guest/generated/bootstrap-android.js");

#[cfg(not(target_os = "android"))]
const BOOTSTRAP: &str = concat!(
    "(function(native){'use strict';\n",
    include_str!("../../../runtime/guest/polyfills.js"),
    "\nconst sdk=()=>{const module={exports:{}};\n",
    include_str!("../../../runtime/guest/generated/api-jsc.js"),
    "\nreturn module.exports;};\n",
    include_str!("shared.js"),
    include_str!("jsc/bootstrap.js"),
    "\n})"
);

pub(super) struct Runtime {
    #[cfg(windows)]
    pub(super) worker: bool,
    api: &'static Api,
    guests: HashMap<String, Guest>,
}

// Xbox JSC shares one executable allocator across context groups. Patching a
// stub switches its entire page from RX to RW, even if a different VM is
// executing another stub on that page. Disabling concurrent JIT compilation
// within each VM does not prevent this. Cover creation, execution (including
// promise jobs), inspection and teardown with the same process-wide gate.
#[cfg(target_vendor = "uwp")]
fn enter_jsc() -> std::sync::MutexGuard<'static, ()> {
    static GATE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    GATE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(target_vendor = "uwp")]
impl Drop for Runtime {
    fn drop(&mut self) {
        // Idle Orchestra workers also release their VM outside execute().
        let _guard = enter_jsc();
        self.guests.clear();
    }
}

impl Runtime {
    pub fn new() -> Result<Self> {
        Ok(Self {
            api: Api::load()?,
            #[cfg(windows)]
            worker: false,
            guests: HashMap::new(),
        })
    }
    pub fn reset(&mut self, id: &str) {
        #[cfg(target_vendor = "uwp")]
        let _guard = enter_jsc();
        self.guests.remove(id);
    }
    pub fn profile_memory(&self, id: &str) -> Option<Value> {
        #[cfg(target_vendor = "uwp")]
        let _guard = enter_jsc();
        self.guests.get(id)?.ctx.memory().ok()
    }
    #[cfg(target_vendor = "uwp")]
    pub fn jit_stats(&self) -> ([u64; 3], [u64; 3]) {
        (
            std::array::from_fn(|i| unsafe { (self.api.installed_count)(i as u32) }),
            std::array::from_fn(|i| unsafe { (self.api.peak_micros)(i as u32) }),
        )
    }
    pub fn execute(
        &mut self,
        id: &str,
        export: &str,
        source: &str,
        budget: usize,
    ) -> Result<Value> {
        #[cfg(target_vendor = "uwp")]
        let _guard = enter_jsc();
        if !self.guests.contains_key(id) {
            self.guests.insert(id.to_owned(), Guest::new(self.api)?);
        }
        let guest = self.guests.get_mut(id).context("missing native context")?;
        ensure!(
            !guest.faulted,
            "mod is faulted; reset it before executing again"
        );
        let turn = Turn {
            ctx: guest.ctx,
            remaining: Cell::new(budget),
            failure: RefCell::new(None),
            started: guest.started,
        };
        guest.faulted = true;
        // Isolated Orchestra jobs can span many frames. Give them the package
        // loading deadline while keeping the simulation turn watchdog unchanged.
        #[cfg(windows)]
        let background = self.worker;
        let result = TURN.set(&turn, || {
            guest.run(
                export,
                source,
                #[cfg(windows)]
                background,
            )
        });
        if let Some(message) = turn.failure.into_inner() {
            anyhow::bail!("{message}")
        }
        guest.faulted = result.is_err();
        result
    }
}

struct Guest {
    ctx: ContextRef,
    dispatch: Ref,
    started: Instant,
    faulted: bool,
}
impl Guest {
    fn new(api: &'static Api) -> Result<Self> {
        // JSGlobalContextCreate creates a unique group with its own globals,
        // heap and microtask queue. No JS value is shared between groups.
        let raw = unsafe { (api.JSGlobalContextCreate)(null_mut()) };
        ensure!(!raw.is_null(), "could not create JavaScriptCore context");
        let ctx = ContextRef { api, raw };
        let mut guest = Self {
            ctx,
            dispatch: null_mut(),
            started: Instant::now(),
            faulted: false,
        };
        unsafe {
            #[cfg(windows)]
            (api.JSContextGroupSetExecutionTimeLimit)(
                (api.JSContextGetGroup)(raw),
                5.,
                None,
                null_mut(),
            );
            let init = ctx.eval(BOOTSTRAP)?;
            ctx.require_function(init)?;
            let native = (api.JSObjectMakeFunctionWithCallback)(raw, null_mut(), bridge);
            let dispatch = ctx.call(init, &[native])?;
            ctx.require_function(dispatch)?;
            (api.JSValueProtect)(raw, dispatch);
            guest.dispatch = dispatch;
            #[cfg(windows)]
            {
                let reject = ctx.call(dispatch, &[ctx.string("reject")])?;
                ctx.require_function(reject)?;
                let mut err = null_mut();
                (api.JSGlobalContextSetUnhandledRejectionCallback)(raw, reject, &mut err);
                ensure!(err.is_null(), "unable to set the rejection handler");
            }
        }
        Ok(guest)
    }
    fn run(&self, export: &str, source: &str, #[cfg(windows)] background: bool) -> Result<Value> {
        let ctx = self.ctx;
        // JSC drains promise jobs at the outermost API return. Keep both
        // the capability scope and the watchdog active through that return.
        #[cfg(windows)]
        {
            let seconds = if background || export == "load_package" {
                5.0
            } else {
                0.5
            };
            unsafe {
                (ctx.api.JSContextGroupSetExecutionTimeLimit)(
                    (ctx.api.JSContextGetGroup)(ctx.raw),
                    seconds,
                    None,
                    null_mut(),
                );
            }
        }
        let value = ctx.call(self.dispatch, &[ctx.string(export), ctx.string(source)])?;
        if export == "evaluate" {
            return Ok(serde_json::from_str(&ctx.text(value, MAX_BUFFER)?)?);
        }
        Ok(Value::Null)
    }
}
impl Drop for Guest {
    fn drop(&mut self) {
        let ContextRef { api, raw } = self.ctx;
        unsafe {
            #[cfg(windows)]
            (api.JSContextGroupClearExecutionTimeLimit)((api.JSContextGetGroup)(raw));
            if !self.dispatch.is_null() {
                (api.JSValueUnprotect)(raw, self.dispatch);
            }
            (api.JSGlobalContextRelease)(raw);
        }
    }
}

struct Turn {
    ctx: ContextRef,
    remaining: Cell<usize>,
    failure: RefCell<Option<String>>,
    started: Instant,
}
scoped_tls_hkt::scoped_thread_local!(static TURN: Turn);

impl Turn {
    fn charge(&self, cost: usize) -> Result<()> {
        let Some(left) = self.remaining.get().checked_sub(cost) else {
            self.failure
                .replace(Some("host call budget exhausted".into()));
            anyhow::bail!("host call budget exhausted")
        };
        self.remaining.set(left);
        Ok(())
    }
    fn invoke(&self, args: &[Ref]) -> Result<Ref> {
        let ctx = self.ctx;
        ensure!(self.failure.borrow().is_none(), "failed turn");
        self.charge(1)?;
        let get = |i: usize| args.get(i).copied().context("missing native argument");
        let number = |i| ctx.number(get(i)?);
        let text = |i, limit| ctx.text(get(i)?, limit);
        let opcode = number(0)?;
        let op = opcode as u8;
        ensure!(f64::from(op) == opcode, "invalid native operation");
        let undefined = || unsafe { (ctx.api.JSValueMakeUndefined)(ctx.raw) };
        if op == 9 {
            self.failure.replace(Some(format!(
                "unhandled promise rejection: {}",
                text(1, 8192).unwrap_or_default()
            )));
            return Ok(undefined());
        }
        ensure!(HOST.is_set(), "missing simulation host");
        let request = match op {
            0 => {
                let request: Value = serde_json::from_str(&text(1, MAX_BUFFER)?)?;
                let result = match request["op"].as_str() {
                    Some("clock") => Ok(json!(self.started.elapsed().as_secs_f64() * 1000.)),
                    Some("memory") => ctx.memory(),
                    _ => HOST.with(|f| match f(HostRequest::Json(request))? {
                        HostReply::Json(value) => Ok(value),
                        _ => anyhow::bail!("invalid reply to JSON request"),
                    }),
                };
                let response = match result {
                    Ok(value) => HostResponse::Value(value),
                    Err(e) => HostResponse::Error(format!("{e:#}")),
                };
                let output = serde_json::to_string(&response)?;
                ensure!(output.len() <= MAX_BUFFER, "engine response exceeds limit");
                return Ok(ctx.string(&output));
            }
            1 => HostRequest::ReadPose {
                entity: text(1, 1024)?,
                world: number(2)? != 0.,
            },
            2 => {
                let field = number(2)?;
                ensure!(matches!(field, 0.0 | 1.0 | 2.0 | 3.0), "invalid pose field");
                HostRequest::Pose {
                    entity: text(1, 1024)?,
                    field: field as i32,
                    values: [
                        number(3)? as f32,
                        number(4)? as f32,
                        number(5)? as f32,
                        number(6)? as f32,
                    ],
                }
            }
            3 => {
                let field = number(4)?;
                ensure!(
                    field.fract() == 0. && (0.0..=u32::MAX as f64).contains(&field),
                    "invalid field"
                );
                HostRequest::Scalar {
                    entity: text(1, 1024)?,
                    kind: text(2, 1024)?,
                    instance: text(3, 32)?.parse()?,
                    field: field as usize,
                    value: number(5)?,
                }
            }
            4 => HostRequest::Sync(serde_json::from_str(&text(1, MAX_BUFFER)?)?),
            5 => HostRequest::Columns(serde_json::from_str(&text(1, 65536)?)?),
            6 => {
                let bytes = ctx.read_bytes(get(2)?, api::F64_ARRAY, 800000)?;
                ensure!(bytes.len() % 8 == 0, "invalid column length");
                self.charge((bytes.len() / 8).saturating_sub(1))?;
                HostRequest::Commit(serde_json::from_str(&text(1, 65536)?)?, bytes)
            }
            7 => {
                let bytes = ctx.read_bytes(get(1)?, api::UINT8, 65536 * 20)?;
                ensure!(bytes.len() % 20 == 0, "invalid movement length");
                self.charge((bytes.len() / 20).saturating_sub(1))?;
                HostRequest::MoveMany(bytes)
            }
            8 => {
                let bytes = ctx.read_bytes(get(2)?, api::UINT8, 32 << 20)?;
                self.charge(bytes.len() / 1024)?;
                HostRequest::GraphicsWrite(serde_json::from_str(&text(1, 1024)?)?, bytes)
            }
            _ => anyhow::bail!("unknown native operation"),
        };
        let HostReply::Bytes(data) = HOST.with(|f| f(request))? else {
            anyhow::bail!("invalid typed response")
        };
        ensure!(data.len() <= MAX_BUFFER, "oversized engine response");
        match op {
            2 | 7 => Ok(ctx.string(std::str::from_utf8(&data)?)),
            8 if data.is_empty() => Ok(undefined()),
            3 | 6 => Ok(undefined()),
            _ => ctx.bytes(&data),
        }
    }
}

// JavaScriptCore owns the argument array until this callback returns.
// Never unwind through C or allow a callback outside the owning turn.
unsafe extern "C" fn bridge(
    ctx: Ref,
    _func: Ref,
    _this: Ref,
    count: usize,
    argv: *const Ref,
    exception: *mut Ref,
) -> Ref {
    let Ok(api) = Api::load() else {
        return null_mut();
    };
    // Android JSC passes the execution frame as JSContextRef. Compare its
    // owning global context with the one that entered this host turn.
    #[cfg(target_os = "android")]
    let ctx = unsafe { (api.JSContextGetGlobalContext)(ctx) };
    let c = ContextRef { api, raw: ctx };
    let result = std::panic::catch_unwind(|| -> Result<Ref> {
        ensure!(TURN.is_set(), "inactive JavaScriptCore host");
        TURN.with(|turn| {
            ensure!(
                turn.ctx.raw == ctx && (1..=7).contains(&count) && !argv.is_null(),
                "invalid JS callback"
            );
            turn.invoke(unsafe { std::slice::from_raw_parts(argv, count) })
        })
    });
    let message = match result {
        Ok(Ok(value)) => return value,
        Ok(Err(e)) => format!("engine operation failed: {e:#}"),
        Err(_) => {
            if TURN.is_set() {
                TURN.with(|turn| turn.failure.replace(Some("native callback failed".into())));
            }
            "native callback failed".into()
        }
    };
    unsafe {
        if !exception.is_null() {
            *exception = c.string(&message);
        }
        (api.JSValueMakeUndefined)(ctx)
    }
}
