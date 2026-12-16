import { scriptOptions } from "./host-fields.ts";
import { writeScalar, isScalar } from "./typed.ts";
import { committedComponents, type ComponentMembership } from "./scene-store.ts";
import { Entity, hydrateReferences } from "./components/ecs.ts";
import { DataType, toWire, fromWire, type Schema } from "./schema.ts";
import { _send } from "./shared.ts";
import {
  _native,
  _installRemovalObserver,
  _readComponentRow,
  customEpoch,
  _commitScalarRow,
  type ComponentRow,
} from "./transport.ts";
import { liveValue } from "./live.ts";
import { Cancelled, _componentScope, _disposeScope } from "./orchestra.ts";

export interface FieldEditor {
  label?: string;
  tooltip?: string;
}

/** Optional schema override and inspector hints for a normal class field. */
export function field<T>(type: DataType<T>, initial: NoInfer<T>, editor: FieldEditor = {}): T {
  if (!(type instanceof DataType)) throw new Error("field needs a Type descriptor");
  return hydrateReferences(fromWire(type.schema, toWire(type.schema, initial)));
}

export interface ComponentDefinition {
  id: string;
  source: string;
  export: string;
  fields: { name: string; schema: Schema; default: unknown; editor?: FieldEditor }[];
}

export type ComponentClass<T extends Component = Component> = new () => T;
type WritableField<T, K extends keyof T> =
  (<U>() => U extends Pick<T, K> ? 1 : 2) extends <U>() => U extends { -readonly [P in K]: T[P] }
    ? 1
    : 2
    ? K
    : never;
export type ComponentData<T> = {
  [K in keyof T as K extends keyof Component
    ? never
    : T[K] extends (...args: any[]) => any
      ? never
      : WritableField<T, K>]: T[K];
};

/** Extend this class to create a custom, persisted component with lifecycle hooks. */
export abstract class Component {
  get orchestra() {
    return _componentScope(this);
  }
  toJSON(): { $entity: string; $component: string } {
    return { $entity: this.entity.id, $component: this.id };
  }
  get id(): string {
    return definitionFor(this.constructor).id;
  }
  get entity(): Entity {
    const binding = bindings.get(this);
    if (!binding || binding.dead) throw new Error("Component is not attached to a live entity");
    return binding.entity;
  }
  start(): void | Promise<void> {}
  /**
   * Called with elapsed simulation time since this instance last ticked.
   * `Input` and `Time` are also available here and describe the latest engine tick.
   */
  tick(deltaSeconds: number): void | Promise<void> {}
  onEnable(): void {}
  onDisable(): void {}
  destroy(): void {}
}

type Binding = {
  order: number;
  verified: number;
  instance: Component;
  entity: Entity;
  definition: ComponentDefinition;
  baseline: Record<string, unknown>;
  active: boolean;
  started: boolean;
  busy: boolean;
  dead: boolean;
  disposing: boolean;
  faulted: boolean;
  delta: number;
  incarnation: string | null;
};
const definitions = new Map<Function, ComponentDefinition>();
const layouts = new Map<string, ComponentDefinition>();
const classes = new Map<string, ComponentClass>();
const bindings = new WeakMap<Component, Binding>();
const instances = new Map<string, Binding>();
let nextOrder = 0;
const emptyTick = Component.prototype.tick;
let lastMembership: ComponentMembership[] | undefined;
export let bindingVersion = 0;
const byEntity = new Map<string, Set<Binding>>();
function untrack(binding: Binding): void {
  lastMembership = undefined;
  bindingVersion++;
  const id = binding.entity.id;
  const bucket = byEntity.get(id);
  bucket?.delete(binding);
  if (!bucket?.size) byEntity.delete(id);
  instances.delete(key(id, binding.definition.id));
}
// Native entity handles contain only the index and generation.
const key = (entity: string, type: string) => entity + "|" + type;
const equal = (a: unknown, b: unknown) => a === b || JSON.stringify(a) === JSON.stringify(b);

/** @internal Resolve lazily so cyclic and forward component links do not hydrate recursively. */
export function _componentReference(id: string, type: string): Component {
  const resolve = (): Component => {
    const row = _readComponentRow(id, type);
    if (row === null) throw new Error(`Component reference '${type}' on '${id}' is unavailable`);
    const instance = _hydrateComponent(id, type, row);
    if (!instance) throw new Error(`Component reference '${type}' is not owned by this mod`);
    return instance;
  };
  return new Proxy({} as Component, {
    getPrototypeOf() {
      return Reflect.getPrototypeOf(resolve());
    },
    has(_target, property) {
      return property === "toJSON" || property in resolve();
    },
    get(_target, property) {
      if (property === "toJSON") return () => ({ $entity: id, $component: type });
      const instance = resolve();
      const value = Reflect.get(instance, property, instance);
      return typeof value === "function" && property !== "constructor"
        ? value.bind(instance)
        : value;
    },
    set(_target, property, value) {
      const instance = resolve();
      return Reflect.set(instance, property, value, instance);
    },
  });
}

function definitionFor(ctor: Function): ComponentDefinition {
  const definition = definitions.get(ctor);
  if (!definition)
    throw new Error("Component class is not registered; export it from a mod source file");
  return definition;
}

/** @internal Called by the trusted host after source inspection. */
export function _registerComponent(ctor: ComponentClass, definition: ComponentDefinition): void {
  if (typeof ctor !== "function" || !(ctor.prototype instanceof Component))
    throw new Error(`Invalid component class '${definition.id}'`);
  if (classes.has(definition.id)) throw new Error(`Duplicate component '${definition.id}'`);
  definition = {
    ...definition,
    fields: definition.fields.map((field) => ({
      ...field,
      schema: scriptOptions(field.schema) as Schema,
    })),
  };
  definitions.set(ctor, definition);
  classes.set(definition.id, ctor);
  layouts.set(definition.id, definition);
}

/** @internal */
export function _componentId(ctor: ComponentClass): string {
  return definitionFor(ctor).id;
}

/** @internal Serialize only declared persistent fields, including nested values. */
export function _serializeComponent(instance: Component): Record<string, unknown> {
  const definition = definitionFor(instance.constructor);
  const data: Record<string, unknown> = Object.create(null);
  for (const field of definition.fields) {
    data[field.name] = toWire(field.schema, (instance as any)[field.name]);
  }
  return data;
}

/** @internal */
export function _hydrateComponent(
  entityId: string,
  type: string,
  row?: ComponentRow,
): Component | null {
  const ctor = classes.get(type);
  if (!ctor) return null;
  const current = row ?? _readComponentRow(entityId, type);
  if (!current) return null;
  const id = key(entityId, type);
  let binding = instances.get(id);
  const incarnation = current.instance_id;
  if (binding && binding.incarnation !== incarnation) {
    untrack(binding);
    dispose(binding);
    binding = undefined;
  }
  if (!binding) {
    const instance = new ctor();
    binding = {
      order: ++nextOrder,
      verified: customEpoch,
      instance,
      entity: new Entity(entityId),
      definition: definitionFor(ctor),
      baseline: current.data,
      active: false,
      started: false,
      busy: false,
      dead: false,
      disposing: false,
      faulted: false,
      delta: 0,
      incarnation,
    };
    bindings.set(instance, binding);
    instances.set(id, binding);
    lastMembership = undefined;
    let bucket = byEntity.get(entityId);
    if (!bucket) byEntity.set(entityId, (bucket = new Set()));
    bucket.add(binding);
    for (const [index, field] of binding.definition.fields.entries()) {
      const scalar = isScalar(field.schema.kind);
      const state = binding;
      const read = () => {
        if (state.dead) throw new Error("Component handle is stale");
        if (state.verified === customEpoch && !state.disposing) return state.baseline[field.name];
        const row = _readComponentRow(state.entity.id, type);
        if (state.disposing) return (row?.data ?? state.baseline)[field.name];
        if (row === null || row.instance_id !== state.incarnation)
          throw new Error("Component handle is stale");
        state.baseline = row.data;
        state.verified = customEpoch;
        return row.data[field.name];
      };
      const write = (value: any) => {
        const previous = read();
        const next = toWire(field.schema, value);
        if (scalar ? previous === next : equal(previous, next)) return;
        if (scalar && state.incarnation !== null) {
          const id = state.entity.id;
          writeScalar(id, type, state.incarnation, index, Number(next));
          // Never mutate the last committed page. Another mod may restore its
          // old value before the next sync, in which case there is no delta.
          state.baseline = { ...state.baseline, [field.name]: next };
          _commitScalarRow(id, type, { instance_id: state.incarnation, data: state.baseline });
          state.verified = customEpoch;
          return;
        }
        _native("component_patch", {
          id: state.entity.id,
          kind: type,
          data: { [field.name]: next },
        });
      };
      Object.defineProperty(instance, field.name, {
        enumerable: true,
        configurable: true,
        get: scalar
          ? read
          : () => {
              const value = read();
              if (field.schema.kind === "optional" && value === null) return undefined;
              return liveValue(read, write, value);
            },
        set: write,
      });
    }
  }

  return binding.instance;
}

function invoke(binding: Binding, callback: () => void | Promise<void>): void {
  try {
    const result = callback();
    if (result && typeof result.then === "function") {
      binding.busy = true;
      void Promise.resolve(result).then(
        () => {
          binding.busy = false;
        },
        (error) => fail(binding, error),
      );
    }
  } catch (error) {
    fail(binding, error);
  }
}
function fail(binding: Binding, error: unknown): void {
  binding.busy = false;
  if (error instanceof Cancelled && (binding.dead || binding.disposing)) return;
  _disposeScope(binding.instance);
  binding.faulted = true;
  _send({
    type: "Log",
    level: "error",
    message: `Component ${binding.definition.id} on ${binding.entity.id} failed: ${String(error)}`,
  });
}
function dispose(binding: Binding): void {
  if (binding.dead || binding.disposing) return;
  binding.disposing = true;
  if (binding.active) invoke(binding, () => binding.instance.onDisable());
  invoke(binding, () => binding.instance.destroy());
  _disposeScope(binding.instance);
  binding.dead = true;
  binding.disposing = false;
}

// Destruction is synchronous too: release listeners before the next engine call.
_installRemovalObserver((removed, kind) => {
  if (!instances.size) return;
  const affected: Binding[] = [];
  if (removed) {
    for (const entity of removed) {
      const bucket = byEntity.get(entity);
      if (bucket) for (const b of bucket) if (!kind || kind === b.definition.id) affected.push(b);
    }
    // Preserve the lifecycle order used for a subtree, regardless of traversal order.
    if (affected.length > 1) affected.sort((a, b) => a.order - b.order);
  } else {
    for (const b of instances.values()) affected.push(b);
  }
  for (const binding of affected) {
    if (binding.dead || binding.disposing) continue;
    const row = _readComponentRow(binding.entity.id, binding.definition.id);
    if (!row || row.instance_id !== binding.incarnation) {
      untrack(binding);
      dispose(binding);
    }
  }
});

/** @internal Authoritative membership and field updates arrive before each Tick. */
export function _componentSnapshot(rows: ComponentMembership[]): void {
  if (rows === lastMembership) return;
  let unchanged = rows.length === instances.size;
  for (const row of rows) {
    if (unchanged) {
      const binding = instances.get(key(row.entity_id, row.component_type));
      unchanged =
        binding !== undefined &&
        binding.incarnation === row.instance_id &&
        binding.active === row.active;
    }
  }
  if (unchanged) {
    lastMembership = rows;
    return;
  }
  const present = new Map(rows.map((row) => [key(row.entity_id, row.component_type), row]));
  for (const [id, binding] of instances) {
    const row = present.get(id);
    if (!row || binding.incarnation !== row.instance_id) {
      untrack(binding);
      dispose(binding);
    }
  }
  for (const row of rows) {
    const current = _readComponentRow(row.entity_id, row.component_type);
    if (!current || current.instance_id !== row.instance_id) continue;
    const instance = _hydrateComponent(row.entity_id, row.component_type, current);
    if (!instance) continue;
    const binding = bindings.get(instance)!;
    if (binding.active !== row.active) {
      binding.active = row.active;
      invoke(binding, () => (row.active ? instance.onEnable() : instance.onDisable()));
    }
  }
}

/** @internal Async hooks do not overlap; synchronous field edits are already committed. */
export function _tickComponents(delta: number): void {
  for (const binding of instances.values()) {
    if (!binding.active || binding.dead || binding.faulted) continue;
    binding.delta += delta;
    if (binding.busy) continue;
    if (!binding.started) {
      binding.started = true;
      invoke(binding, () => binding.instance.start());
    }
    if (binding.busy || binding.faulted || binding.dead || !binding.active) continue;
    const elapsed = binding.delta;
    binding.delta = 0;
    if (binding.instance.tick !== emptyTick) invoke(binding, () => binding.instance.tick(elapsed));
  }
}

/** @internal */
export function _shutdownComponents(): void {
  for (const binding of instances.values()) dispose(binding);
  instances.clear();
  lastMembership = undefined;
  bindingVersion++;
  byEntity.clear();
}

/** @internal Reconcile only this mod's class instances from native scene data. */
export function _syncSceneComponents(): void {
  _componentSnapshot(committedComponents(layouts));
}
/** A single scalar draft edit can reuse the same validated native field writer. */
export function _patchScalar(
  id: string,
  ctor: ComponentClass,
  name: string,
  value: unknown,
): boolean {
  const def = definitionFor(ctor);
  const index = def.fields.findIndex((f) => f.name === name);
  if (index < 0 || !isScalar(def.fields[index]!.schema.kind)) return false;
  const row = _readComponentRow(id, def.id);
  if (!row?.instance_id) return false;
  writeScalar(id, def.id, row.instance_id, index, Number(value));
  _commitScalarRow(id, def.id, {
    instance_id: row.instance_id,
    data: { ...row.data, [name]: value },
  });
  return true;
}

/** @internal Leave untouched containers in wire format. A first read materializes
 * a detached value, so nested mutations still participate in the final diff. */
export function _editComponentDraft<T extends Component>(
  ctor: ComponentClass<T>,
  data: Record<string, unknown>,
  edit: (draft: T) => unknown,
): Record<string, unknown> {
  const instance = new ctor();
  const fields = definitionFor(ctor).fields;
  const deferred = new Map<string, () => unknown>();
  for (const { name, schema } of fields) {
    const raw = data[name];
    if (isScalar(schema.kind) || raw === null || typeof raw !== "object") {
      (instance as any)[name] = hydrateReferences(fromWire(schema, raw));
      continue;
    }
    const assign = (value: unknown) => {
      Object.defineProperty(instance, name, {
        value,
        writable: true,
        enumerable: true,
        configurable: true,
      });
      deferred.delete(name);
      return value;
    };
    const get = () => assign(hydrateReferences(fromWire(schema, raw)));
    deferred.set(name, get);
    Object.defineProperty(instance, name, {
      get,
      set: assign,
      enumerable: true,
      configurable: true,
    });
  }
  const result = edit(instance);
  if (result && typeof (result as any).then === "function")
    throw new Error("Component edits must be synchronous");
  const patch: Record<string, unknown> = Object.create(null);
  for (const { name, schema } of fields) {
    if (
      deferred.has(name) &&
      Object.getOwnPropertyDescriptor(instance, name)?.get === deferred.get(name)
    )
      continue;
    const value = toWire(schema, (instance as any)[name]);
    if (isScalar(schema.kind) ? data[name] !== value : !equal(data[name], value))
      patch[name] = value;
  }
  return patch;
}
/** @internal */
export function _componentFields(ctor: ComponentClass, data: any): Record<string, unknown> {
  return Object.fromEntries(
    definitionFor(ctor).fields.map((field) => [
      field.name,
      hydrateReferences(fromWire(field.schema, data[field.name])),
    ]),
  );
}
