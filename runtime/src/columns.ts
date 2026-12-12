import type { ComponentClass, ComponentData } from "./component.ts";
import { _componentId, bindingVersion } from "./component.ts";
import { readColumns, commitColumns } from "./typed.ts";
import { _installPoseRows, _invalidateColumns, type ComponentRow } from "./transport.ts";

export type ColumnSelector =
  | readonly ["core:transform", "x" | "y" | "z"]
  | readonly [ComponentClass, string];
export type ColumnSpec = Readonly<Record<string, ColumnSelector>>;
export interface ColumnBatch<S extends ColumnSpec> {
  readonly ids: readonly string[];
  readonly count: number;
  readonly columns: { readonly [K in keyof S]: Float64Array };
  commit(): void;
}
export interface ColumnQuery<S extends ColumnSpec> {
  read(): ColumnBatch<S>;
}

type Meta = {
  layout: string;
  poses: string;
  values: string;
  ids?: string[];
  instances?: (string | null)[];
};
type ScalarField<T> = { [K in keyof T]-?: T[K] extends number | boolean ? K : never }[keyof T];
type CheckedColumns<S extends ColumnSpec> = {
  [K in keyof S]: S[K] extends readonly [infer C extends ComponentClass, infer F]
    ? F extends ScalarField<ComponentData<InstanceType<C>>>
      ? S[K]
      : never
    : S[K];
};
export function createQuery<const S extends ColumnSpec>(
  spec: S & CheckedColumns<S>,
): ColumnQuery<S> {
  const keys = Object.keys(spec);
  if (!keys.length || keys.length > 64) throw new RangeError("Expected 1 to 64 fields");
  const fields = keys.map((key) => {
    const [selector, name] = spec[key]!;
    return [typeof selector === "string" ? selector : _componentId(selector), name] as const;
  });
  const kinds = [...new Set(fields.map((f) => f[0]))];
  let layout = "",
    members: readonly string[] = Object.freeze([]);
  return {
    read() {
      const packet = readColumns(JSON.stringify({ kinds, fields, layout }));
      if (!packet) throw new Error("Missing query data");
      const meta: Meta = JSON.parse(packet.meta);
      if (meta.ids) members = Object.freeze(meta.ids);
      layout = meta.layout;
      const ids = members,
        count = ids.length;
      const values = packet.values;
      if (values.length !== keys.length * count) throw new Error("Invalid column layout");
      const columns = Object.create(null);
      for (let i = 0; i < keys.length; i++)
        columns[keys[i]!] = values.subarray(i * count, (i + 1) * count);
      const request = JSON.stringify({
        kinds,
        fields,
        layout,
        poses: meta.poses,
        values: meta.values,
      });
      let committed = false;
      return {
        ids,
        count,
        columns: Object.freeze(columns),
        commit() {
          if (committed) throw new Error("Batch already committed");
          commitColumns(request, values);
          committed = true;
          _invalidateColumns();
        },
      };
    },
  };
}

// A small cache for ordinary live queries. None of the private buffers escape to mods.
// Never cache derived snapshot values (e.g. core:world_transform) as live components.
interface CachedQuery {
  layout: string;
  poses: string;
  binding: number;
  rows: readonly unknown[];
  transforms?: Map<string, ComponentRow>;
  ids: string[];
}
const cached = new Map<string, CachedQuery>();
export function liveQuery<T>(
  kinds: string[],
  make: (id: string) => T,
  names?: string[],
): readonly T[] {
  const key = JSON.stringify([kinds, names]);
  const old = cached.get(key);
  const fresh = old?.binding === bindingVersion ? old : undefined;
  const packet = readColumns(
    JSON.stringify({ kinds, live: true, layout: fresh?.layout, poses: fresh?.poses }),
  );
  if (!packet && fresh) {
    if (fresh.transforms) _installPoseRows(fresh.transforms);
    return fresh.rows as readonly T[];
  }
  if (!packet) throw new Error("Missing query membership");
  const meta: Meta = JSON.parse(packet.meta);
  const ids = meta.ids ?? fresh!.ids;
  const poses = meta.instances ? new Map<string, ComponentRow>() : fresh?.transforms;
  if (poses) {
    const v = packet.values;
    if (v.length !== ids.length * 10) throw new Error("Invalid pose buffer");
    for (let i = 0; i < ids.length; i++) {
      const id = ids[i]!,
        o = i * 10;
      const data = {
        position: [v[o], v[o + 1], v[o + 2]],
        rotation: [v[o + 3], v[o + 4], v[o + 5], v[o + 6]],
        scale: [v[o + 7], v[o + 8], v[o + 9]],
      };
      if (meta.instances) poses.set(id, { data, instance_id: meta.instances[i]! });
      else poses.get(id)!.data = data;
    }
    _installPoseRows(poses);
  }
  const rows = meta.ids ? Object.freeze(ids.map(make)) : (fresh!.rows as readonly T[]);
  if (!old && cached.size >= 8) cached.delete(cached.keys().next().value!);
  cached.set(key, {
    ids,
    layout: meta.layout,
    poses: meta.poses,
    binding: bindingVersion,
    rows,
    transforms: poses,
  });
  return rows;
}
