//! Engine-owned Wasm VM instances and bounded synchronous capability calls.
#[cfg(not(target_arch = "wasm32"))]
use anyhow::Context;
use anyhow::ensure;
use serde_json::{Value, json};
use std::collections::HashMap;
#[cfg(not(any(target_os = "ios", all(target_vendor = "uwp", feature = "xbox-player"))))]
#[cfg(not(target_arch = "wasm32"))]
use wasmtime::Config;
#[cfg(not(target_arch = "wasm32"))]
use wasmtime::{
    Caller, Engine, Instance, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder,
};

#[cfg(any(
    target_os = "ios",
    target_os = "macos",
    target_os = "android",
    all(
        windows,
        target_arch = "x86_64",
        any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
    )
))]
mod jsc;
mod request;
#[cfg(not(target_arch = "wasm32"))]
mod typed;
pub use request::{HostReply, HostRequest};
#[cfg(target_arch = "wasm32")]
mod browser;

#[derive(serde::Deserialize, Debug)]
pub struct MixinTarget {
    pub target: String,
    pub method: String,
    pub args: Vec<String>,
    pub typed: bool,
    pub reason: String,
}

enum Transform {
    Modules,
    AndroidModules,
    Loading,
    Declarations,
    MixinTargets,
}

// Module compilation parses declarations and emits every source in one
// compiler call. Give large source trees bounded extra work for emit only.
// The compiler also processes imported SDK modules. Keep scaling the
// source budget up to 2 MiB for large desktop tools. This never applies
// to mod loading, eval, or a simulation turn.
fn compiler_fuel(script_bytes: usize) -> u64 {
    let extra_kib = (script_bytes / 1024).min(2048).saturating_sub(256);
    100_000_000_000 + extra_kib as u64 * 250_000_000
}

const MAX_BUFFER: usize = 64 * 1024 * 1024;
pub fn valid_mod_id(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-')
        })
}
scoped_tls_hkt::scoped_thread_local!(static mut HOST: for<'a> &'a mut (dyn FnMut(HostRequest) -> anyhow::Result<HostReply> + 'a));

#[derive(serde::Serialize)]
#[serde(rename_all = "lowercase")]
enum HostResponse {
    Value(Value),
    Error(String),
}

#[derive(Clone)]
pub struct EmbeddedLimits {
    pub memory_bytes: usize,
    pub fuel_per_turn: u64,
    pub calls_per_turn: usize,
}
impl Default for EmbeddedLimits {
    fn default() -> Self {
        Self {
            memory_bytes: 384 * 1024 * 1024,
            fuel_per_turn: 2_000_000_000,
            calls_per_turn: 100_000,
        }
    }
}
#[cfg(not(target_arch = "wasm32"))]
struct HostState {
    active: bool,
    remaining_calls: usize,
    response: Vec<u8>,
    limits: StoreLimits,
    started: std::time::Instant,
}
#[cfg(not(target_arch = "wasm32"))]
struct Guest {
    store: Store<HostState>,
    instance: Instance,
    faulted: bool,
}
/// Execution and compilation are separate. A warm JSC player can load its
/// source cache without compiling the Wasm compiler or starting another VM.
pub struct SimulationRuntime(Backend);
enum Backend {
    Wasm(EmbeddedRuntime),
    #[cfg(any(
        target_os = "ios",
        target_os = "macos",
        target_os = "android",
        all(
            windows,
            target_arch = "x86_64",
            any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
        )
    ))]
    Jsc(jsc::Runtime),
}

impl SimulationRuntime {
    /// Share the immutable compiled guest. Stores, context groups, module
    /// instances and the host callback stay on the creating musician.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn worker_factory(&self) -> impl Fn() -> anyhow::Result<Self> + Send + Sync + use<> {
        let compiled = match &self.0 {
            Backend::Wasm(vm) => Some((vm.engine.clone(), vm.module.clone())),
            #[cfg(any(
                target_os = "ios",
                target_os = "macos",
                target_os = "android",
                all(
                    windows,
                    target_arch = "x86_64",
                    any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
                )
            ))]
            Backend::Jsc(_) => None,
        };
        move || {
            if let Some((engine, module)) = &compiled {
                return Ok(Self(Backend::Wasm(EmbeddedRuntime {
                    engine: engine.clone(),
                    module: module.clone(),
                    guests: HashMap::new(),
                    limits: EmbeddedLimits {
                        memory_bytes: 96 * 1024 * 1024,
                        calls_per_turn: 128,
                        ..EmbeddedLimits::default()
                    },
                })));
            }
            let runtime = Self::for_player(Some("jsc-trusted"))?;
            #[cfg(all(
                windows,
                target_arch = "x86_64",
                any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
            ))]
            let runtime = {
                let mut worker = runtime;
                if let Backend::Jsc(vm) = &mut worker.0 {
                    vm.worker = true;
                }
                worker
            };
            Ok(runtime)
        }
    }

    pub fn for_player(_packaged: Option<&str>) -> anyhow::Result<Self> {
        // Only a dedicated trusted player can select native execution on
        // Xbox. Neither mod content nor a runtime setting can enable it.
        #[cfg(target_vendor = "uwp")]
        let selection = if cfg!(feature = "xbox-jsc-trusted") {
            Some("jsc-trusted")
        } else {
            Some("wasm")
        };
        #[cfg(any(target_os = "ios", target_os = "android"))]
        let selection = Some(_packaged.unwrap_or("wasm"));
        #[cfg(not(any(target_vendor = "uwp", target_os = "ios", target_os = "android")))]
        let value = std::env::var_os("WHATEVER_SCRIPT_VM");
        #[cfg(not(any(target_vendor = "uwp", target_os = "ios", target_os = "android")))]
        let selection = _packaged.or_else(|| value.as_ref().map_or(Some("wasm"), |s| s.to_str()));

        match selection {
            Some("wasm" | "") => Ok(Self(Backend::Wasm(EmbeddedRuntime::bundled()?))),
            #[cfg(any(
                target_os = "ios",
                target_os = "macos",
                target_os = "android",
                all(
                    windows,
                    target_arch = "x86_64",
                    any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
                )
            ))]
            Some("jsc-trusted") => Ok(Self(Backend::Jsc(jsc::Runtime::new()?))),
            _ => anyhow::bail!("unsupported WHATEVER_SCRIPT_VM selection on this platform"),
        }
    }

    pub fn uses_jsc(&self) -> bool {
        !matches!(self.0, Backend::Wasm(_))
    }

    /// Sample on the simulation thread between deliveries. No script is executed.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn profile_memory(&mut self, id: &str) -> Option<Value> {
        match &mut self.0 {
            Backend::Wasm(vm) => {
                let guest = vm.guests.get_mut(id)?;
                let memory = guest.instance.get_memory(&mut guest.store, "memory")?;
                Some(json!({"backend":"wasm","linearMemoryBytes":memory.data_size(&guest.store)}))
            }
            #[cfg(any(
                target_os = "ios",
                target_os = "macos",
                target_os = "android",
                all(
                    windows,
                    target_arch = "x86_64",
                    any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
                )
            ))]
            Backend::Jsc(vm) => vm.profile_memory(id),
        }
    }

    #[cfg(target_vendor = "uwp")]
    /// Process-wide installation counts and longest successful compilations
    /// in microseconds. Both arrays follow baseline, DFG, FTL order.
    pub fn jit_stats(&self) -> Option<([u64; 3], [u64; 3])> {
        #[cfg(all(target_arch = "x86_64", feature = "xbox-jsc-trusted"))]
        if let Backend::Jsc(vm) = &self.0 {
            return Some(vm.jit_stats());
        }
        None
    }

    /// Browser promises and DOM callbacks may resume between simulation ticks.
    #[cfg(target_arch = "wasm32")]
    pub fn with_web_host<R>(
        handler: &mut dyn FnMut(HostRequest) -> anyhow::Result<HostReply>,
        run: impl FnOnce() -> R,
    ) -> R {
        HOST.set(handler, run)
    }

    pub fn scoped_calls(
        &mut self,
        mod_id: &str,
        export: &str,
        input: &str,
        handler: &mut dyn FnMut(HostRequest) -> anyhow::Result<HostReply>,
    ) -> anyhow::Result<Value> {
        match &mut self.0 {
            #[cfg(not(target_arch = "wasm32"))]
            Backend::Wasm(vm) if export == "deliver" => vm.scoped_calls(
                mod_id,
                "evaluate",
                &format!("__deliver({input});null"),
                handler,
            ),
            Backend::Wasm(vm) => vm.scoped_calls(mod_id, export, input, handler),
            #[cfg(any(
                target_os = "ios",
                target_os = "macos",
                target_os = "android",
                all(
                    windows,
                    target_arch = "x86_64",
                    any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
                )
            ))]
            Backend::Jsc(vm) => {
                ensure!(valid_mod_id(mod_id), "invalid mod identity");
                ensure!(input.len() <= MAX_BUFFER, "script source exceeds limit");
                HOST.set(handler, || {
                    vm.execute(
                        mod_id,
                        export,
                        input,
                        EmbeddedLimits::default().calls_per_turn,
                    )
                })
            }
        }
    }

    pub fn reset(&mut self, mod_id: &str) {
        match &mut self.0 {
            Backend::Wasm(vm) => vm.reset(mod_id),
            #[cfg(any(
                target_os = "ios",
                target_os = "macos",
                target_os = "android",
                all(
                    windows,
                    target_arch = "x86_64",
                    any(not(target_vendor = "uwp"), feature = "xbox-jsc-trusted")
                )
            ))]
            Backend::Jsc(vm) => vm.reset(mod_id),
        }
    }
}

#[cfg(target_arch = "wasm32")]
use browser::Guest;

pub struct EmbeddedRuntime {
    #[cfg(not(target_arch = "wasm32"))]
    engine: Engine,
    #[cfg(not(target_arch = "wasm32"))]
    module: Module,
    guests: HashMap<String, Guest>,
    limits: EmbeddedLimits,
}
#[cfg(not(target_arch = "wasm32"))]
fn memory(caller: &mut Caller<'_, HostState>) -> anyhow::Result<Memory> {
    caller
        .get_export("memory")
        .and_then(|export| export.into_memory())
        .context("guest memory is missing")
}
#[cfg(not(target_arch = "wasm32"))]
fn range(pointer: i32, length: i32) -> anyhow::Result<(usize, usize)> {
    ensure!(
        pointer >= 0 && length >= 0 && length as usize <= MAX_BUFFER,
        "guest buffer exceeds limit"
    );
    Ok((pointer as usize, length as usize))
}
impl EmbeddedRuntime {
    /// The single bundled VM image, also used by the engine's source-cache key.
    pub fn bundled_bytes() -> &'static [u8] {
        include_bytes!("../../runtime/dist/whatever-script-guest.wasm")
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn bundled() -> anyhow::Result<Self> {
        static COMPILED: std::sync::OnceLock<Result<(Engine, Module), String>> =
            std::sync::OnceLock::new();
        let (engine, module) = COMPILED
            .get_or_init(|| {
                Self::new(Self::bundled_bytes(), EmbeddedLimits::default())
                    .map(|runtime| (runtime.engine, runtime.module))
                    .map_err(|error| format!("{error:#}"))
            })
            .as_ref()
            .map_err(|error| anyhow::anyhow!(error.clone()))?;
        Ok(Self {
            engine: engine.clone(),
            module: module.clone(),
            guests: HashMap::new(),
            limits: EmbeddedLimits::default(),
        })
    }

    pub fn scoped(
        &mut self,
        mod_id: &str,
        export: &str,
        input: &str,
        handler: &mut dyn FnMut(Value) -> anyhow::Result<Value>,
    ) -> anyhow::Result<Value> {
        self.scoped_calls(mod_id, export, input, &mut |op| {
            let HostRequest::Json(value) = op else {
                anyhow::bail!("typed calls unavailable")
            };
            handler(value).map(HostReply::Json)
        })
    }

    pub fn scoped_calls(
        &mut self,
        mod_id: &str,
        export: &str,
        input: &str,
        handler: &mut dyn FnMut(HostRequest) -> anyhow::Result<HostReply>,
    ) -> anyhow::Result<Value> {
        let previous = self.limits.fuel_per_turn;
        if export == "load_package" {
            self.limits.fuel_per_turn = 10_000_000_000;
        }
        let result = HOST.set(handler, || self.execute(mod_id, export, input));
        self.limits.fuel_per_turn = previous;
        result
    }

    pub fn compile(
        &mut self,
        owner: &str,
        files: &std::collections::BTreeMap<String, String>,
    ) -> anyhow::Result<Value> {
        self.compile_modules(owner, files, false)
    }

    pub fn compile_modules(
        &mut self,
        owner: &str,
        files: &std::collections::BTreeMap<String, String>,
        system: bool,
    ) -> anyhow::Result<Value> {
        self.transform_sources(owner, files, system, Transform::Modules)
    }
    pub fn compile_android_jsc(
        &mut self,
        owner: &str,
        files: &std::collections::BTreeMap<String, String>,
    ) -> anyhow::Result<Value> {
        self.transform_sources(owner, files, true, Transform::AndroidModules)
    }
    /// Compiler-only callbacks are scoped to this call. They cannot reach
    /// the mod host, evaluate source files or expose engine capabilities.
    pub fn compile_with_progress(
        &mut self,
        owner: &str,
        files: &std::collections::BTreeMap<String, String>,
        system: bool,
        report: &mut dyn FnMut(&str, &str, usize, usize),
    ) -> anyhow::Result<Value> {
        HOST.set(
            &mut |request| {
                let HostRequest::Json(row) = request else {
                    anyhow::bail!("unexpected compiler operation")
                };
                ensure!(row["op"] == "compileProgress", "unknown compiler operation");
                report(
                    row["stage"].as_str().unwrap_or_default(),
                    row["file"].as_str().unwrap_or_default(),
                    row["index"].as_u64().unwrap_or_default() as usize,
                    row["count"].as_u64().unwrap_or_default() as usize,
                );
                Ok(HostReply::Json(Value::Null))
            },
            || self.transform_sources(owner, files, system, Transform::Loading),
        )
    }
    pub fn declarations(
        &mut self,
        owner: &str,
        files: &std::collections::BTreeMap<String, String>,
    ) -> anyhow::Result<std::collections::BTreeMap<String, String>> {
        Ok(serde_json::from_value(self.transform_sources(
            owner,
            files,
            false,
            Transform::Declarations,
        )?)?)
    }
    /// Read signatures using the embedded compiler. Never evaluate the target script.
    pub fn mixin_targets(
        &mut self,
        owner: &str,
        path: &str,
        source: String,
    ) -> anyhow::Result<Vec<MixinTarget>> {
        let files = std::collections::BTreeMap::from([(path.to_owned(), source)]);
        Ok(serde_json::from_value(self.transform_sources(
            owner,
            &files,
            false,
            Transform::MixinTargets,
        )?)?)
    }
    fn transform_sources(
        &mut self,
        owner: &str,
        files: &std::collections::BTreeMap<String, String>,
        system: bool,
        task: Transform,
    ) -> anyhow::Result<Value> {
        let previous = self.limits.fuel_per_turn;
        let request = serde_json::to_string(&json!({"owner":owner,"files":files,"system":system,
            "androidJsc":system && (cfg!(target_os = "android") || matches!(task,Transform::AndroidModules)),
            "progress":matches!(task,Transform::Loading),
            "typesOnly":matches!(task,Transform::Declarations),
            "inspectTargets":matches!(task,Transform::MixinTargets)}))?;
        let source_size = match task {
            Transform::Loading | Transform::Modules | Transform::AndroidModules => files
                .iter()
                .filter(|(name, _)| !name.ends_with(".json"))
                .map(|(_, source)| source.len())
                .sum(),
            _ => 0,
        };
        self.limits.fuel_per_turn = compiler_fuel(source_size);
        let result = self.execute("compiler", "compile_sources", &request);
        self.limits.fuel_per_turn = previous;
        if result.is_err() {
            self.reset("compiler");
        }
        result
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl EmbeddedRuntime {
    /// Accept a portable Wasm guest, never a serialized native-code cache from a mod.
    pub fn new(guest: &[u8], limits: EmbeddedLimits) -> anyhow::Result<Self> {
        ensure!(
            guest.len() <= 16 * 1024 * 1024,
            "guest module exceeds size limit"
        );
        #[cfg(all(target_vendor = "uwp", feature = "xbox-player"))]
        let (engine, module) = {
            ensure!(
                guest == Self::bundled_bytes(),
                "Xbox supports only the built-in script VM"
            );
            crate::linked_guest::load()?
        };
        #[cfg(target_os = "ios")]
        let (engine, module) = {
            ensure!(
                guest == Self::bundled_bytes(),
                "iOS supports only the built-in script VM"
            );
            let engine = crate::ios_engine::engine()?;
            // SAFETY: only the version-matched, precompiled Pulley guest from
            // our build host is embedded. Never deserialize bytes from a mod.
            let image = include_bytes!("../../runtime/dist/ios-guest.cwasm");
            let module = unsafe { Module::deserialize(&engine, image.as_slice()) }?;
            (engine, module)
        };
        #[cfg(not(any(target_os = "ios", all(target_vendor = "uwp", feature = "xbox-player"))))]
        let (engine, module) = {
            let mut config = Config::new();
            #[cfg(all(target_vendor = "uwp", feature = "uwp-interpreter"))]
            config.target("pulley64").map_err(anyhow::Error::from)?;
            config.consume_fuel(true);
            config.max_wasm_stack(1024 * 1024);
            let engine = Engine::new(&config)?;
            let module = Module::new(&engine, guest)
                .map_err(anyhow::Error::from)
                .context("compile JavaScript Wasm guest")?;
            (engine, module)
        };
        for import in module.imports() {
            ensure!(
                matches!(
                    (import.module(), import.name()),
                    (
                        "whatever",
                        "request"
                            | "response"
                            | "scalar"
                            | "pose"
                            | "read_pose"
                            | "component_sync"
                            | "move_many"
                            | "graphics_write"
                            | "read_columns"
                            | "commit_columns"
                    ) | ("env", "__rquickjs_host_now_us")
                ),
                "unsupported guest import '{}::{}'",
                import.module(),
                import.name()
            );
        }
        Ok(Self {
            engine,
            module,
            guests: HashMap::new(),
            limits,
        })
    }

    fn create_guest(&self) -> anyhow::Result<Guest> {
        let state = HostState {
            active: false,
            remaining_calls: 0,
            response: Vec::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(self.limits.memory_bytes)
                .memories(1)
                .instances(1)
                .tables(1)
                .build(),
            started: std::time::Instant::now(),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|state| &mut state.limits);
        store.set_fuel(self.limits.fuel_per_turn)?;
        let mut linker = Linker::new(&self.engine);
        linker.func_wrap("env", "__rquickjs_host_now_us", || {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0.0, |time| time.as_secs_f64() * 1_000_000.0)
        })?;
        linker.func_wrap(
            "whatever",
            "request",
            |mut caller: Caller<'_, HostState>,
             pointer: i32,
             length: i32|
             -> wasmtime::Result<i32> {
                let result = (|| -> anyhow::Result<i32> {
                    let (pointer, length) = range(pointer, length)?;
                    ensure!(
                        caller.data().active,
                        "engine calls require an active simulation turn"
                    );
                    ensure!(
                        caller.data().remaining_calls > 0,
                        "host call budget exhausted"
                    );
                    caller.data_mut().remaining_calls -= 1;
                    let input = memory(&mut caller)?
                        .data(&caller)
                        .get(pointer..pointer + length)
                        .context("engine request is outside guest memory")?;
                    let operation: Value = serde_json::from_slice(input)?;
                    let output = match operation["op"].as_str() {
                        Some("clock") => Ok(json!(
                            caller.data().started.elapsed().as_secs_f64() * 1000.0
                        )),
                        Some("memory") => {
                            let size = memory(&mut caller)?.data_size(&caller);
                            Ok(json!({"backend":"wasm","linearMemoryBytes":size,"heapUsedBytes":null,"heapCapacityBytes":null,"heap_used":size,"rss":size}))
                        }
                        _ if HOST.is_set() => {
                            HOST.with(|callback| match callback(HostRequest::Json(operation))? {
                                HostReply::Json(value) => Ok(value),
                                _ => anyhow::bail!("invalid reply to JSON request"),
                            })
                        }
                        _ => {
                            anyhow::bail!("engine capability requires an active simulation context")
                        }
                    };
                    let response = match output {
                        Ok(value) => HostResponse::Value(value),
                        Err(error) => HostResponse::Error(format!("{error:#}")),
                    };
                    let bytes = serde_json::to_vec(&response)?;
                    ensure!(bytes.len() <= MAX_BUFFER, "engine response exceeds limit");
                    let length = bytes.len() as i32;
                    caller.data_mut().response = bytes;
                    Ok(length)
                })();
                result.map_err(|error| wasmtime::Error::msg(format!("{error:#}")))
            },
        )?;
        linker.func_wrap(
            "whatever",
            "response",
            |mut caller: Caller<'_, HostState>,
             pointer: i32,
             length: i32|
             -> wasmtime::Result<i32> {
                let result = (|| -> anyhow::Result<i32> {
                    let (pointer, length) = range(pointer, length)?;
                    ensure!(
                        caller.data().active && length == caller.data().response.len(),
                        "invalid response buffer"
                    );
                    let bytes = std::mem::take(&mut caller.data_mut().response);
                    memory(&mut caller)?.write(&mut caller, pointer, &bytes)?;
                    Ok(length as i32)
                })();
                result.map_err(|error| wasmtime::Error::msg(format!("{error:#}")))
            },
        )?;
        typed::link(&mut linker)?;
        let instance = linker.instantiate(&mut store, &self.module)?;
        let initialize = instance.get_typed_func::<(), i32>(&mut store, "initialize")?;
        ensure!(
            initialize.call(&mut store, ())? == 0,
            "JavaScript guest initialization failed"
        );
        Ok(Guest {
            store,
            instance,
            faulted: false,
        })
    }

    #[cfg(test)]
    pub fn evaluate(&mut self, mod_id: &str, source: &str) -> anyhow::Result<Value> {
        self.execute(mod_id, "evaluate", source)
    }
    fn execute(&mut self, mod_id: &str, export: &str, source: &str) -> anyhow::Result<Value> {
        ensure!(valid_mod_id(mod_id), "invalid mod identity");
        ensure!(source.len() <= MAX_BUFFER, "script source exceeds limit");
        if !self.guests.contains_key(mod_id) {
            self.guests.insert(mod_id.into(), self.create_guest()?);
        }
        let guest = self.guests.get_mut(mod_id).context("guest disappeared")?;
        ensure!(
            !guest.faulted,
            "mod is faulted; reset it before executing again"
        );
        guest.store.set_fuel(self.limits.fuel_per_turn)?;
        guest.store.data_mut().remaining_calls = self.limits.calls_per_turn;
        guest.store.data_mut().active = true;
        let result = (|| -> anyhow::Result<Value> {
            let allocate = guest
                .instance
                .get_typed_func::<i32, i32>(&mut guest.store, "allocate")?;
            let pointer = allocate.call(&mut guest.store, source.len() as i32)?;
            ensure!(pointer > 0, "guest source allocation failed");
            let memory = guest
                .instance
                .get_memory(&mut guest.store, "memory")
                .context("guest memory")?;
            memory.write(&mut guest.store, pointer as usize, source.as_bytes())?;
            let evaluate = guest
                .instance
                .get_typed_func::<(i32, i32), i32>(&mut guest.store, export)?;
            let status = evaluate.call(&mut guest.store, (pointer, source.len() as i32))?;
            let deallocate = guest
                .instance
                .get_typed_func::<(i32, i32), ()>(&mut guest.store, "deallocate")?;
            deallocate.call(&mut guest.store, (pointer, source.len() as i32))?;
            let result_pointer = guest
                .instance
                .get_typed_func::<(), i32>(&mut guest.store, "result_pointer")?
                .call(&mut guest.store, ())?;
            let result_length = guest
                .instance
                .get_typed_func::<(), i32>(&mut guest.store, "result_length")?
                .call(&mut guest.store, ())?;
            let (result_pointer, result_length) = range(result_pointer, result_length)?;
            let mut output = vec![0; result_length];
            memory.read(&guest.store, result_pointer, &mut output)?;
            ensure!(
                status == 0,
                "JavaScript exception: {}",
                String::from_utf8_lossy(&output)
            );
            let drain = guest
                .instance
                .get_typed_func::<(), i32>(&mut guest.store, "drain_jobs")?;
            if drain.call(&mut guest.store, ())? != 0 {
                let pointer = guest
                    .instance
                    .get_typed_func::<(), i32>(&mut guest.store, "result_pointer")?
                    .call(&mut guest.store, ())?;
                let length = guest
                    .instance
                    .get_typed_func::<(), i32>(&mut guest.store, "result_length")?
                    .call(&mut guest.store, ())?;
                let (pointer, length) = range(pointer, length)?;
                let mut message = vec![0; length];
                memory.read(&guest.store, pointer, &mut message)?;
                anyhow::bail!(
                    "JavaScript microtask failed: {}",
                    String::from_utf8_lossy(&message)
                );
            }
            serde_json::from_slice(&output).context("invalid JavaScript result")
        })();
        guest.store.data_mut().active = false;
        guest.store.data_mut().response.clear();
        if result.is_err() {
            guest.faulted = true;
        }
        result
    }
}
impl EmbeddedRuntime {
    pub fn reset(&mut self, mod_id: &str) {
        self.guests.remove(mod_id);
    }
}

#[test]
fn compiler_budget_is_bounded_for_large_source_trees() {
    assert_eq!(compiler_fuel(256 * 1024), 100_000_000_000);
    assert_eq!(compiler_fuel(456 * 1024), 150_000_000_000);
    assert_eq!(compiler_fuel(656 * 1024), 200_000_000_000);
    assert_eq!(compiler_fuel(1024 * 1024), 292_000_000_000);
    assert_eq!(compiler_fuel(2048 * 1024), 548_000_000_000);
    assert_eq!(compiler_fuel(usize::MAX), 548_000_000_000);
}
