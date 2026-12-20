import { createRuntime } from "./browser.js";

const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });
const empty = new Uint8Array();

// Most graphs execute synchronously inside the engine's load call. Only
// top-level await needs a promise. Link cycles before executing either side.
function execute(record, path) {
  if (path.has(record)) return;
  if ("error" in record) throw record.error;
  if (record.started) return record.ready;
  record.started = true;
  const next = new Set(path);
  next.add(record);
  let pending;
  for (const dep of record.imports) {
    const visit = () => execute(dep, next);
    pending = pending ? pending.then(visit) : visit();
  }
  const run = record.execute;
  try {
    record.ready = pending ? pending.then(run) : run();
  } catch (error) {
    record.error = error;
    throw error;
  }
  return record.ready;
}

export function guestFactory(scripts, host, resume) {
  return id => {
    const modules = scripts[id];
    if (!modules) throw Error("Missing browser modules for " + id);
    const start = performance.now();
    let active = false;
    let remaining = 0;
    let queued;
    let failure;

    function native(op, a, b, c, d, e, f) {
      // Promise continuations and DOM events run after the Rust call returns.
      // Re-enter only for those operations, never on the synchronous tick path.
      if (!active) return resume(id, () => nativeCall(op, a, b, c, d, e, f));
      return nativeCall(op, a, b, c, d, e, f);
    }
    function nativeCall(op, a, b, c, d, e, f) {
      const cost = op === 6 ? b.length : op === 7 ? a.length / 20 :
        op === 8 ? 1 + Math.floor(b.byteLength / 1024) : 1;
      remaining -= Math.max(1, cost);
      if (remaining < 0) throw Error("Script host call budget exhausted");
      switch (op) {
        case 0:
          if (a === '{"op":"clock"}') return '{"value":' + (performance.now() - start) + '}';
          return decoder.decode(host.webHostJson(encoder.encode(a), performance.now() - start));
        case 1: return host.webHostPose(a, true, b, 0, 0, 0, 0);
        case 2: return decoder.decode(host.webHostPose(a, false, b, c, d, e, f));
        case 3: return host.webHostScalar(a, b, BigInt(c), d, e);
        case 4: return host.webHostData(0, encoder.encode(a), empty);
        case 5: return host.webHostData(1, encoder.encode(a), empty);
        case 6: return host.webHostData(2, encoder.encode(a), new Uint8Array(b.buffer, b.byteOffset, b.byteLength));
        case 7: return decoder.decode(host.webHostData(3, empty, a));
        case 8: return host.webHostData(4, encoder.encode(a), b);
        default: throw Error("Unknown SDK operation");
      }
    }

    const { api, Buffer, createLoader } = createRuntime(native);
    function boot({ entry, mode, sdk_imports, definitions }) {
      api.__mode(mode);
      const load = createLoader(modules, sdk_imports, (factory, system) => factory(system, Buffer), execute);
      let pending;
      for (const def of definitions) {
        const register = source => api.__register(source[def.export], def);
        const link = () => {
          const source = load(def.source);
          if (source instanceof Promise) return source.then(register);
          register(source);
        };
        pending = pending ? pending.then(link) : link();
      }
      const result = pending ? pending.then(() => load(entry)) : load(entry);
      if (result instanceof Promise) {
        queued = [];
        result.then(() => {
          const messages = queued;
          queued = undefined;
          for (const msg of messages) api.__deliver(msg);
        }).catch(error => { failure = error ?? Error('Module initialization failed'); });
      }
    }
    return (command, source, budget) => {
      if (failure) throw failure;
      remaining = budget;
      active = true;
      try {
        if (command === "load_package") return boot(JSON.parse(source));
        if (command !== "deliver") throw Error("Unknown browser script command");
        const message = JSON.parse(source);
        if (!queued) return api.__deliver(message);
        if (queued.length >= 4096) throw Error("Module initialization did not finish");
        queued.push(message);
      } finally {
        active = false;
      }
    };
  };
}
