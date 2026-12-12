// Rename only engine-owned fields. Dictionary keys, script data, IDs, and message
// payloads are supplied by mods and must cross the bridge byte-for-byte.
const camel = (key: string) => key.replace(/_([a-z])/g, (_, c: string) => c.toUpperCase());
const snake = (key: string) => key.replace(/[A-Z]/g, (c) => "_" + c.toLowerCase());

type ScriptKey<K> = K extends `${infer A}_${infer B}` ? `${A}${Capitalize<ScriptKey<B>>}` : K;
export type ScriptFields<T> = T extends object ? { [K in keyof T as ScriptKey<K>]: T[K] } : T;
type HostKey<K> = K extends `${infer C}${infer Tail}`
  ? `${C extends Lowercase<C> ? C : `_${Lowercase<C>}`}${HostKey<Tail>}`
  : K;
export type HostFields<T> = T extends object ? { [K in keyof T as HostKey<K>]: T[K] } : T;

export function scriptFields<T extends object>(record: T): ScriptFields<T> {
  return Object.fromEntries(
    Object.entries(record).map(([k, v]) => [camel(k), v]),
  ) as ScriptFields<T>;
}

// Only for schema descriptors and Rapier configuration. Schema field names are
// string values. Joint axis maps and motor options already use SDK spelling.
function options(value: unknown, key: (s: string) => string): unknown {
  if (value === null || typeof value !== "object") return value;
  if (Array.isArray(value)) return value.map((v) => options(v, key));
  return Object.fromEntries(
    Object.entries(value).map(([k, v]) => [
      key(k),
      k === "limits" || k === "motors" ? v : options(v, key),
    ]),
  );
}
export const hostOptions = (value: unknown) => options(value, snake);
export const scriptOptions = (value: unknown) => options(value, camel);

function componentFields(kind: string, data: any, toHost: boolean): any {
  if (!data) return data;
  switch (kind) {
    case "core:camera":
    case "core:text_renderer":
      return toHost ? hostOptions(data) : scriptOptions(data);
    case "core:physics_world":
    case "core:rigid_body":
    case "core:collider":
    case "core:joint":
      if (data.rapier)
        return {
          ...data,
          rapier: toHost ? hostOptions(data.rapier) : scriptOptions(data.rapier),
        };
  }
  return data;
}
export const scriptComponent = (kind: string, data: unknown) => componentFields(kind, data, false);
export const hostComponent = (kind: string, data: unknown) => componentFields(kind, data, true);
