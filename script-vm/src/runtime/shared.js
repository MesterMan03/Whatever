// Shared by JavaScriptCore and the browser. The platform supplies native,
// sdk, a per-mod globalThis, and the module instantiation strategy.
const decoder = new TextDecoder("utf-8", { fatal: true });
function packet(bytes) {
  if (!bytes.length) return null;
  const length = new DataView(bytes.buffer).getUint32(0, true);
  const start = 4 + length;
  if (start > bytes.length || (bytes.length - start) % 8) throw Error("Invalid component packet");
  const meta = decoder.decode(bytes.subarray(4, start));
  const values = start % 8
    ? new Float64Array(bytes.buffer.slice(start))
    : new Float64Array(bytes.buffer, start);
  return { meta, values };
}
function instanceId(view) {
  const low = view.getUint32(0, true);
  const high = view.getUint32(4, true);
  if (!high) return low ? String(low) : null;
  if (view.getBigUint64) return String(view.getBigUint64(0, true));
  // 2^32 = 4294 * 10^6 + 967296. Both intermediate integers fit in 53 bits.
  const tail = high * 967296 + low;
  return String(high * 4294 + Math.floor(tail / 1000000)) + String(tail % 1000000).padStart(6, "0");
}
function readPose(entity, world) {
  const bytes = native(1, entity, world ? 1 : 0);
  if (!bytes.length) return null;
  const view = new DataView(bytes.buffer);
  const v = new Float32Array(bytes.buffer, 8, 10);
  const row = {
    instance_id: instanceId(view),
    data: {
      position: [v[0], v[1], v[2]],
      rotation: [v[3], v[4], v[5], v[6]],
      scale: [v[7], v[8], v[9]],
    },
  };
  if (world) {
    row.ancestors = [];
    for (let i = 48; i < bytes.length; i += 8)
      row.ancestors.push(view.getUint32(i, true) + ":" + view.getUint32(i + 4, true));
  }
  return row;
}
Object.assign(globalThis, {
  __engineCall: (json) => native(0, json),
  __readPose: readPose,
  __writePose: (id, field, x, y, z, w) => native(2, id, field, x, y, z, w),
  __writeScalar: (id, kind, instance, field, value) => native(3, id, kind, instance, field, value),
  __componentSync: (versions) => packet(native(4, versions)),
  __readColumns: (request) => packet(native(5, request)),
  __commitColumns: (request, values) => native(6, request, values),
  __moveMany: (rows) => native(7, rows),
  __graphicsWrite: (request, data) => native(8, request, data),
});
const api = sdk();
const apiName = "@whatever-engine/api";
function createLoader(modules, sdkImports = {}, instantiate, run) {
  const records = new Map();
  const suffixes = ["", ".ts", ".tsx", ".js", ".jsx", ".mts", ".cts", ".mjs", ".cjs", ".json", "/index.ts", "/index.js"];
  function resolve(base, specifier) {
    if (specifier === apiName) return apiName;
    const allowed = Object.hasOwn(sdkImports, base) ? sdkImports[base] : sdkImports[""];
    if (typeof specifier === "string" && specifier.startsWith("@mods/") &&
        allowed?.includes(specifier) && Object.hasOwn(modules,specifier)) return specifier;
    if (base.startsWith("@mods/") || typeof specifier !== "string" || !specifier.startsWith(".") || specifier.includes("\\"))
      throw Error("Whatever module policy denied: " + specifier);
    const parts = base.split("/");
    parts.pop();
    for (const part of specifier.split("/")) {
      if (!part || part === ".") continue;
      if (part === "..") {
        if (!parts.length) throw Error("Source import escapes mod root");
        parts.pop();
      } else parts.push(part);
    }
    const path = parts.join("/");
    if (path.startsWith("@mods/")) throw Error("Import a public SDK by its @mods/ name");
    for (const suffix of suffixes) if (Object.hasOwn(modules, path + suffix)) return path + suffix;
    throw Error("Local source not found: " + specifier);
  }
  // Instantiate first to connect live bindings through cycles. Only execute
  // modules reachable from the entry, component definitions or a dynamic import.
  function link(name) {
    if (records.has(name)) return records.get(name);
    if (!Object.hasOwn(modules, name)) throw Error("Unknown module " + name);
    const exports = Object.create(null);
    const subscribers = [];
    const record = { exports, subscribers, imports: [] };
    records.set(name, record);
    function publish(key, value) {
      if (typeof key === "object") {
        for (const field of Object.keys(key)) publish(field, key[field]);
        return key;
      }
      if (!Object.hasOwn(exports, key) || !Object.is(exports[key], value)) {
        exports[key] = value;
        for (const setter of subscribers) setter(exports);
      }
      return value;
    }
    let registration;
    const register = (imports, declare) => { registration = { imports, declare }; };
    instantiate(modules[name], { register });
    if (!registration) throw Error("Missing module record for " + name);
    const { setters, execute } = registration.declare(publish, {
      id: name,
      meta: { url: name },
      import: async (specifier) => load(resolve(name, specifier)),
    });
    record.execute = execute;
    registration.imports.forEach((specifier, i) => {
      const target = resolve(name, specifier);
      const setter = setters[i];
      if (target === apiName) return setter?.(api);
      const other = link(target);
      record.imports.push(other);
      if (setter) {
        other.subscribers.push(setter);
        setter(other.exports);
      }
    });
    return record;
  }
  function load(name) {
    if (name === apiName) return api;
    const record = link(name);
    const ready = run(record, new Set());
    return ready ? ready.then(() => record.exports) : record.exports;
  }
  return load;
}
