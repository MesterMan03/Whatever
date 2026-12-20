// This body runs inside the private bootstrap function with native and sdk in scope.
if (!Object.hasOwn) {
  Object.defineProperty(Object, "hasOwn", {
    configurable: true, writable: true,
    value: (object, key) => Object.prototype.hasOwnProperty.call(object, key),
  });
}
const parse = JSON.parse;
const describe = (error) => {
  try {
    return String(error) + "\n" + (error?.stack ?? "");
  } catch {
    return "JavaScript exception";
  }
};
function instantiate(source, system) {
  new Function("System", '"use strict";\n' + source)(system);
}
async function run(record, path) {
  if (path.has(record)) return;
  if (!record.ready) {
    const next = new Set(path);
    next.add(record);
    record.ready = Promise.resolve().then(async () => {
      for (const dep of record.imports) await run(dep, next);
      const execute = record.execute;
      await execute();
    });
  }
  await record.ready;
}
async function boot({ modules, definitions, mode, entry, sdk_imports, worker }) {
  const load = createLoader(modules, sdk_imports, instantiate, run);
  api.__mode(mode);
  globalThis.console = Object.freeze(Object.fromEntries(
    ["log", "info", "warn", "error", "debug", "trace"].map(level => [level, (...args) =>
      api.Engine.log(level === "error" ? "error" : level === "warn" ? "warn" : "info",
        args.map(v => typeof v === "string" ? v : JSON.stringify(v)).join(" "))]),
  ));
  for (const definition of definitions) {
    const source = await load(definition.source);
    api.__register(source[definition.export], definition);
  }
  const exports = await load(entry);
  if (worker) globalThis.__perform = job => api.__perform(exports, job);
  globalThis.__ready = true;
}
return (operation, input) => {
  try {
    switch (operation) {
      case "reject": return (_, reason) => native(9, describe(reason));
      case "load_package":
        boot(parse(input)).catch(error => { globalThis.__bootError = describe(error); });
        return;
      case "deliver":
        api.__deliver(parse(input));
        return;
      case "evaluate": {
        const value = (0, eval)(input);
        return JSON.stringify(value === undefined ? null : value);
      }
      default: throw Error("Unknown script operation");
    }
  } catch (error) {
    throw describe(error);
  }
};
