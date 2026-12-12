import { hydrateReferences } from "./components/ecs.ts";
const mutators = new Set([
  "push",
  "pop",
  "shift",
  "unshift",
  "splice",
  "sort",
  "reverse",
  "fill",
  "copyWithin",
]);
const copy = (value: any): any => JSON.parse(JSON.stringify(value));

/** A nested value whose edits are committed synchronously through its owning component. */
export function liveValue(read: () => any, write: (value: any) => void, initial = read()): any {
  if (initial === null || typeof initial !== "object") return initial;
  if (typeof initial.$entity === "string") return hydrateReferences(initial);
  const target = Array.isArray(initial) ? [] : {};
  return new Proxy(target, {
    get(_target, key, receiver) {
      if (key === "toJSON") return () => read();
      const current = read();
      if (Array.isArray(current) && typeof key === "string" && mutators.has(key)) {
        return (...args: unknown[]) => {
          // A detached array also gives sort callbacks and removed elements real references.
          const next = hydrateReferences(read());
          const result = (Array.prototype as any)[key].apply(next, args);
          write(next);
          return result === next ? receiver : result;
        };
      }
      if (key === Symbol.iterator && Array.isArray(current))
        return function* () {
          for (let i = 0; ; i++) {
            const array = read();
            if (i >= array.length) return;
            yield liveValue(
              () => read()[i],
              (value) => {
                const data = copy(read());
                data[i] = value;
                write(data);
              },
              array[i],
            );
          }
        };
      const value = current[key];
      if (typeof value === "function") return value.bind(receiver);
      if (value === null || typeof value !== "object") return value;
      return liveValue(
        () => read()[key],
        (value) => {
          const data = copy(read());
          data[key] = value;
          write(data);
        },
        value,
      );
    },
    set(_target, key, value) {
      const data = copy(read());
      data[key] = value;
      write(data);
      return true;
    },
    deleteProperty(_target, key) {
      const data = copy(read());
      delete data[key];
      write(data);
      return true;
    },
    ownKeys() {
      return Reflect.ownKeys(read());
    },
    has(_target, key) {
      return Reflect.has(read(), key);
    },
    getOwnPropertyDescriptor(_target, key) {
      const desc = Reflect.getOwnPropertyDescriptor(read(), key);
      if (!desc) return undefined;
      // Committed pages can be frozen. Only the proxy target's array length is fixed.
      desc.configurable = !(Array.isArray(target) && key === "length");
      if (!("value" in desc)) return desc;
      desc.writable = true;
      if (desc.value === null || typeof desc.value !== "object") return desc;
      return {
        ...desc,
        value: liveValue(
          () => read()[key],
          (v) => {
            const data = copy(read());
            data[key] = v;
            write(data);
          },
          desc.value,
        ),
      };
    },
    defineProperty() {
      throw new Error("Use assignment to edit a live value");
    },
    preventExtensions() {
      throw new Error("Cannot freeze a live value");
    },
    setPrototypeOf() {
      throw new Error("Cannot change a live value's prototype");
    },
  });
}
