import { componentSync, isScalar } from "./typed.ts";
import type { ComponentDefinition, Component } from "./component.ts";
/** Private revisioned scene store. Protocol data never contains script instances. */
export interface EntityMetadata {
  name: string;
  enabled: boolean;
  active: boolean;
  parent: string | null;
  children: string[];
  tags: string[];
}
export interface EntityRecord {
  id: string;
  metadata: EntityMetadata;
  components: Record<string, any>;
  instances: Record<string, string>;
}
export type DeepReadonly<T> = T extends Component
  ? T
  : T extends (...args: any[]) => any
    ? T
    : T extends object
      ? { readonly [K in keyof T]: DeepReadonly<T[K]> }
      : T;
/** @deprecated Ordinary component access now returns live, mutable handles. */
export type ComponentSnapshot<T> = T;

import {
  _installScriptRows,
  _entityAlive,
  _native,
  _readComponentRow,
  type ComponentRow,
} from "./transport.ts";
const aliases = new Map<string, string>();
export function immutable<T>(value: T): DeepReadonly<T> {
  if (value && typeof value === "object" && !Object.isFrozen(value)) {
    for (const child of Object.values(value)) immutable(child);
    Object.freeze(value);
  }
  return value as DeepReadonly<T>;
}
export const canonical = (id: string): string => aliases.get(id) ?? id;
export const hasSceneRevision = (): boolean => true;
export const sceneRevision = (): number => _native("scene_info").revision;
export const sceneCamera = (): string | null => _native("scene_info").camera;
export const readEntity = (id: string): EntityRecord | null =>
  _native("entity_record", { id: canonical(id) });
export const readMetadata = (id: string): EntityMetadata | null =>
  _native("entity_metadata", { id: canonical(id) });
export const entityAlive = (id: string): boolean => _entityAlive(canonical(id));
export function resolveEntityAlias(alias: string, id: string): void {
  aliases.set(alias, id);
}
export function rejectEntityAlias(alias: string): void {
  aliases.delete(alias);
}
export const listEntityIds = (): string[] => _native("entity_list");
export function queryEntityIds(kinds: readonly string[]): string[] {
  return _native("query_entities", { kinds });
}
export function queryTagIds(query: {
  all?: readonly string[];
  any?: readonly string[];
  none?: readonly string[];
  includeDisabled?: boolean;
}): string[] {
  return _native("query_tags", { query });
}
export const worldTransform = (id: string): any =>
  _readComponentRow(canonical(id), "core:world_transform")?.data ?? null;

export type ComponentMembership = ComponentRow & {
  entity_id: string;
  component_type: string;
  active: boolean;
};
type Page = { rows: ComponentMembership[]; values: Float64Array };
type Change = {
  revision: number;
  start: number;
  end: number;
  rows?: ComponentMembership[];
  patches?: [number, string, unknown][];
};
const byType = new Map<string, Map<string, ComponentMembership>>();
const pages = new Map<string, Page>();
const revisions: Record<string, number> = Object.create(null);
let ordered: ComponentMembership[] = [];

// Numeric fields are packed in declaration order. Keep the page private and
// project it onto the row so editComponent and lifecycle callbacks see one view.
function installPage(
  def: ComponentDefinition,
  rows: ComponentMembership[],
  values: Float64Array,
): Page {
  const fields = def.fields.filter((f) => isScalar(f.schema.kind));
  if (fields.length * rows.length !== values.length) throw Error("Invalid component layout");
  let cursor = 0;
  for (const row of rows) {
    row.component_type = def.id;
    row.active = true;
    for (const name of Object.keys(row.data)) immutable(row.data[name]);
    for (const field of fields) {
      const slot = cursor++;
      const bool = field.schema.kind === "bool";
      Object.defineProperty(row.data, field.name, {
        enumerable: true,
        get: () => (bool ? values[slot] !== 0 : values[slot]),
      });
    }
  }
  byType.set(def.id, new Map(rows.map((row) => [row.entity_id, row])));
  return { rows, values };
}

export function committedComponents(
  defs: ReadonlyMap<string, ComponentDefinition>,
): ComponentMembership[] {
  if (!defs.size) return [];
  for (const kind of defs.keys()) revisions[kind] ??= 0;
  const packet = componentSync(JSON.stringify(revisions));
  _installScriptRows(byType);
  if (!packet) return ordered;
  const changed: Record<string, Change> = JSON.parse(packet.meta);
  let structural = false;
  for (const [kind, delta] of Object.entries(changed)) {
    const { start, end } = delta;
    if (delta.rows) {
      pages.set(kind, installPage(defs.get(kind)!, delta.rows, packet.values.slice(start, end)));
      structural = true;
    } else {
      const page = pages.get(kind)!;
      for (let i = start; i < end; i += 2) page.values[packet.values[i]!] = packet.values[i + 1]!;
      for (const [i, name, value] of delta.patches ?? [])
        page.rows[i]!.data[name] = immutable(value);
    }
    revisions[kind] = delta.revision;
  }
  if (structural) ordered = Array.from(defs.keys()).flatMap((kind) => pages.get(kind)?.rows ?? []);
  return ordered;
}
/** An explicitly requested retained snapshot; ordinary entity access is live. */
export class SceneSnapshot {
  readonly revision = sceneRevision();
  readonly #records = new Map(listEntityIds().map((id) => [id, immutable(readEntity(id)!)]));
  has(id: string): boolean {
    return this.#records.has(canonical(id));
  }
  get(id: string): DeepReadonly<EntityRecord> | null {
    return this.#records.get(canonical(id)) ?? null;
  }
  entities(): readonly DeepReadonly<EntityRecord>[] {
    return Object.freeze([...this.#records.values()]);
  }
}
