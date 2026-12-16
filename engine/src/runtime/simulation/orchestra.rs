//! Native bridge for isolated computations. A mod can name only its own
//! compiled exports. The simulation's host callback never leaves its thread.
use crate::script::ScriptPackage;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicUsize, Ordering},
    mpsc::TryRecvError,
};
use whatever_orchestra::{Cancellation, Conductor, Job, Performance};
use whatever_script_vm::SimulationRuntime;

const MAX_NODES: usize = 256;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_GROUPS: usize = 8;
const MAX_MUSICIANS: usize = 32;

fn capacity(available: usize, limit: Option<usize>) -> usize {
    // The Conductor already leaves two logical CPUs for the rest of the
    // engine. A process-wide profiling ceiling can only lower this budget.
    let ceiling = limit.filter(|&n| n > 0).unwrap_or(MAX_MUSICIANS);
    available.clamp(1, MAX_MUSICIANS).min(ceiling)
}

#[derive(Deserialize)]
struct Node {
    module: String,
    name: String,
    // Negative indices point into the shared literal table, nonnegative
    // indices point into the preceding results of the same submission.
    args: Vec<i32>,
    #[serde(default)]
    operation: String,
    #[serde(default)]
    cost: u32,
    #[serde(default)]
    hidden: bool,
}
struct Package {
    mod_id: String,
    mode: String,
    source: Arc<ScriptPackage>,
    values: Vec<String>,
    bytes: AtomicUsize,
}
// Borrow the compiled sources while serializing. Building a temporary JSON
// tree would duplicate every module for each Musician during cold start.
#[derive(Serialize)]
struct WorkerEntry<'a> {
    modules: &'a BTreeMap<String, String>,
    sdk_imports: &'a BTreeMap<String, Vec<String>>,
    mode: &'a str,
    entry: &'a str,
    definitions: [(); 0],
    worker: bool,
}
struct Work {
    package: Arc<Package>,
    node: Node,
}
struct Pending {
    id: u32,
    performance: Performance<String>,
    nodes: Vec<(Cancellation, bool)>,
}
type Factory = Arc<dyn Fn() -> Result<SimulationRuntime> + Send + Sync>;
struct Musician {
    factory: Factory,
    vm: Option<SimulationRuntime>,
    loaded: Weak<ScriptPackage>,
    module: String,
}

impl Musician {
    fn run(&mut self, work: Work, inputs: Vec<Arc<String>>) -> Result<String> {
        let Work { node, package: p } = work;
        let mut values = Vec::new();
        let mut inputs = inputs.iter();
        let mut bytes = 0;
        for i in node.args {
            let value = if i < 0 {
                &p.values[(!i) as usize]
            } else {
                inputs.next().context("missing input")?.as_ref()
            };
            bytes += value.len();
            ensure!(bytes <= MAX_BYTES, "too many bytes in worker arguments");
            values.push(value);
        }
        let mut deny = |_| anyhow::bail!("Orchestra computations cannot use live engine services");
        if self.module != node.module
            || !Weak::ptr_eq(&self.loaded, &Arc::downgrade(&p.source))
            || self.vm.is_none()
        {
            self.vm = None;
            let mut vm = (self.factory)()?;
            let payload = serde_json::to_string(&WorkerEntry {
                modules: &p.source.modules,
                sdk_imports: &p.source.sdk_imports,
                mode: &p.mode,
                entry: &node.module,
                definitions: [],
                worker: true,
            })?;
            vm.scoped_calls(&p.mod_id, "load_package", &payload, &mut deny)?;
            vm.scoped_calls(
                &p.mod_id,
                "evaluate",
                "if(!globalThis.__ready)throw Error(globalThis.__bootError||'Worker initialization failed');null",
                &mut deny,
            )?;
            self.vm = Some(vm);
            self.loaded = Arc::downgrade(&p.source);
            self.module = node.module;
        }
        let vm = self.vm.as_mut().context("missing worker VM")?;
        let source = format!(
            "__perform({})",
            serde_json::to_string(&(node.name, node.operation, values))?
        );
        let Value::String(result) = vm.scoped_calls(&p.mod_id, "evaluate", &source, &mut deny)?
        else {
            anyhow::bail!("invalid composition output");
        };
        ensure!(
            p.bytes.fetch_add(result.len(), Ordering::Relaxed) + result.len() <= MAX_BYTES,
            "Orchestra result budget exceeded"
        );
        Ok(result)
    }
}
pub(super) struct Orchestra {
    factory: Factory,
    capacity: usize,
    pool: Option<Conductor<Work, String>>,
    pending: HashMap<String, Vec<Pending>>,
}
impl Orchestra {
    pub fn new(vm: &SimulationRuntime) -> Self {
        Self {
            factory: Arc::new(vm.worker_factory()),
            capacity: capacity(
                whatever_orchestra::parallelism(),
                std::env::var("WHATEVER_ORCHESTRA_LIMIT")
                    .ok()
                    .and_then(|v| v.parse().ok()),
            ),
            pool: None,
            pending: HashMap::new(),
        }
    }
    pub fn remove(&mut self, id: &str) {
        for p in self.pending.remove(id).into_iter().flatten() {
            p.performance.cancel.cancel();
        }
    }
    pub fn call(
        &mut self,
        id: &str,
        source: &Arc<ScriptPackage>,
        mode: String,
        mut req: Value,
    ) -> Result<Value> {
        let total: usize = self.pending.values().map(Vec::len).sum();
        let groups = self.pending.entry(id.into()).or_default();
        let group = || {
            req["id"]
                .as_u64()
                .and_then(|i| u32::try_from(i).ok())
                .context("invalid performance id")
        };
        match req["action"].as_str() {
            Some("available") => Ok(
                json!({"available":true, "musicians":self.pool.as_ref().map_or(self.capacity,Conductor::width)}),
            ),
            Some("cancel") => {
                let key = group()?;
                if let Some(p) = groups.iter().find(|p| p.id == key) {
                    if let Some(index) = req["index"].as_u64() {
                        if let Some((token, _)) = p.nodes.get(index as usize) {
                            token.cancel();
                        }
                    } else {
                        p.performance.cancel.cancel();
                    }
                }
                Ok(Value::Null)
            }
            Some("poll") => {
                // Limit the work in any one simulation turn. Never block for a result.
                for (i, p) in groups.iter().enumerate() {
                    let report = match p.performance.finished.try_recv() {
                        Ok(v) => v,
                        Err(TryRecvError::Empty) => continue,
                        Err(TryRecvError::Disconnected) => anyhow::bail!("Orchestra stopped"),
                    };
                    let p = groups.swap_remove(i);
                    let results: Vec<_> = report
                        .results
                        .into_iter()
                        .zip(p.nodes)
                        .map(|(r, (token, hidden))| {
                            if token.cancelled() {
                                return json!({"error":"cancelled"});
                            }
                            match r {
                                Ok(_) if hidden => Value::Null,
                                Ok(v) => {
                                    let mut result = json!({});
                                    result["value"] = Value::String(Arc::unwrap_or_clone(v));
                                    result
                                }
                                Err(e) => json!({"error":e}),
                            }
                        })
                        .collect();
                    let ms = |d: &std::time::Duration| d.as_secs_f64() * 1000.;
                    let mut reply = json!({
                        "id": p.id,
                        "stats": {
                            "jobs": results.len(),
                            "musicians": self.pool.as_ref().map(Conductor::width),
                            "peak": report.peak,
                            "elapsedMs": ms(&report.elapsed),
                            "busyMs": ms(&report.busy),
                            "startMs": report.starts.iter().map(ms).collect::<Vec<_>>(),
                            "lanes": report.lanes,
                            "jobMs": report.timings.iter().map(ms).collect::<Vec<_>>()
                        }
                    });
                    reply["results"] = Value::Array(results);
                    return Ok(reply);
                }
                Ok(Value::Null)
            }
            Some("submit") => {
                let key = group()?;
                ensure!(
                    groups.len() < MAX_GROUPS && total < 32,
                    "Orchestra queue full"
                );
                ensure!(!groups.iter().any(|p| p.id == key), "duplicate performance");
                ensure!(
                    req["nodes"]
                        .as_array()
                        .is_some_and(|v| v.len() <= MAX_NODES),
                    "too many jobs"
                );
                ensure!(
                    req["values"].as_array().is_some_and(|v| v.len() <= 4096),
                    "too many values"
                );
                let nodes: Vec<Node> = serde_json::from_value(req["nodes"].take())?;
                let values: Vec<String> = serde_json::from_value(req["values"].take())?;
                let bytes = values.iter().map(String::len).sum::<usize>();
                ensure!(bytes <= MAX_BYTES, "Orchestra input budget exceeded");
                let package = Arc::new(Package {
                    mod_id: id.into(),
                    mode,
                    source: source.clone(),
                    values,
                    bytes: AtomicUsize::new(bytes),
                });
                let mut jobs = Vec::with_capacity(nodes.len());
                let mut tokens = Vec::with_capacity(nodes.len());
                for node in nodes {
                    ensure!(
                        node.module.len() <= 512
                            && !node.module.starts_with('@')
                            && source.modules.contains_key(&node.module),
                        "unknown worker module"
                    );
                    ensure!(
                        node.name.len() <= 256
                            && node.args.len() <= 256
                            && matches!(node.operation.as_str(), "" | "map" | "reduce" | "finale"),
                        "invalid composition"
                    );
                    let mut after = Vec::new();
                    for &arg in &node.args {
                        if arg >= 0 {
                            after.push(arg as usize);
                        } else {
                            ensure!((!arg as usize) < package.values.len(), "invalid argument");
                        }
                    }
                    let (hidden, cost) = (node.hidden, node.cost);
                    let mut job = Job::new(
                        Work {
                            package: package.clone(),
                            node,
                        },
                        after,
                    );
                    job.cost = cost.clamp(1, 1_000_000);
                    tokens.push((job.cancel.clone(), hidden));
                    jobs.push(job);
                }
                if self.pool.is_none() {
                    let factory = self.factory.clone();
                    self.pool = Some(Conductor::with_idle_timeout(
                        self.capacity,
                        Some(std::time::Duration::from_secs(20)),
                        move || {
                            let mut worker = Musician {
                                factory: factory.clone(),
                                vm: None,
                                loaded: Weak::new(),
                                module: String::new(),
                            };
                            move |work, inputs| {
                                worker.run(work, inputs).map_err(|e| {
                                    worker.vm = None;
                                    let mut message = format!("{e:#}");
                                    message.truncate(message.floor_char_boundary(2048));
                                    message
                                })
                            }
                        },
                    )?);
                }
                let latency =
                    std::time::Duration::from_millis(req["latency"].as_u64().unwrap_or(8).min(32));
                let performance = self
                    .pool
                    .as_ref()
                    .context("no conductor")?
                    .play_with(jobs, latency)
                    .map_err(anyhow::Error::msg)?;
                groups.push(Pending {
                    id: key,
                    performance,
                    nodes: tokens,
                });
                Ok(json!({"available":true}))
            }
            _ => anyhow::bail!("unknown Orchestra operation"),
        }
    }
}
impl Drop for Orchestra {
    fn drop(&mut self) {
        for p in self.pending.values().flatten() {
            p.performance.cancel.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_capacity_respects_the_engine_budget_and_optional_lower_limits() {
        assert_eq!(capacity(1, None), 1);
        assert_eq!(capacity(30, None), 30);
        assert_eq!(capacity(126, None), 32);
        assert_eq!(capacity(30, Some(6)), 6);
        assert_eq!(capacity(30, Some(0)), 30);
        assert_eq!(capacity(4, Some(32)), 4);
    }
}
