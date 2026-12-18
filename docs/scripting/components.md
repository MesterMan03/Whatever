# `Type`, `Struct`, and custom `Component` classes

The common schema system is shared by components and networking. `Network.Type` and
`Network.Struct` remain aliases. Numeric descriptors are `Type.I32`, `Type.F64`, and
`Type.VarInt`; `.with({ min?, max? })` returns an immutable constrained descriptor.
Other descriptors are `Type.Bool`, `Type.String.with({ maxLength? })`,
`Type.Array(element, { maxLength? })`, `Type.Optional(inner)`, and `Struct(fields)`.
`Infer<typeof descriptor>` obtains the TypeScript value type.

Components also support `Type.Nullable(inner)`, `Type.Enum(["a", "b"])`,
`Type.Tuple(...elements)`, `Type.Entity`, and `Type.Asset`. Entity values are explicit
references; asset values are VFS strings (an empty string represents no asset).
Network packets and client-data definitions accept the original codec-supported
subset; component-only types are rejected during network registration. Existing
packet bytes, field order, and fingerprints are unchanged.

Optional fields use `undefined` in JavaScript and the private ABI null marker;
nullable fields use an explicit `null`. Optional and nullable wrappers cannot be
combined. Bounds, lengths, tuples, enum choices and undeclared struct keys are
validated in both the SDK and native engine.

```ts
import { Component, Entity, Type, field } from "@whatever-engine/api";

export class Health extends Component {
  static readonly type = "game:health";
  value = field(Type.I32.with({ min: 0, max: 100 }), 100, {
    label: "Health", tooltip: "Current hit points.",
  });
  target: Entity | null = null;
  private elapsed = 0;

  override start() { /* this.entity is available here */ }
  override tick(deltaSeconds: number) { this.elapsed += deltaSeconds; }
  override onEnable() {}
  override onDisable() {}
  override destroy() {}
}
```

Exported named class declarations are discovered in the owning mod's local JS/TS source files, excluding assets and node_modules.
A stable `static readonly type = "mod_id:name"` is recommended; otherwise the ID is
`mod_id:ClassName`. Component IDs belong to their mod and must be unique. The
engine/editor run the embedded TypeScript compiler to extract schemas without
evaluating mod code or running project configuration.
The VM loads discovered class modules through its contained resolver before
the script entry. Keep component modules free of top-level scene mutations;
initialize game state in `start()` or an `init` event.

Public writable instance fields are persisted and exposed in the inspector. The
extractor supports inherited fields, numbers, booleans, strings, string-literal
choices, arrays, fixed tuples, plain nested objects, optional fields, and nullable
entity references. `field(type, default, { label?, tooltip? })` overrides an inferred
schema and supplies inspector hints; it returns the normal typed field value.
Static, readonly, private/protected and `#private` fields, methods and getters are
excluded. Defaults must be literals or supported literal constants; arbitrary
calls and recursive data are diagnosed with a source location. Constructors must
work without arguments. `id`, `entity`, and lifecycle names are reserved.

Rust validates schemas before scene loading and validates every component write,
including editor edits and class field updates. Missing fields receive class
defaults; unknown fields and unregistered component names are rejected. Scene
loading rolls back invalid instances atomically. Class instances stay in their
owning mod VM; other mods exchange validated data, not methods.

Each entity/component pair has one persistent instance. Native membership is
reconciled before each tick and after removals; fields read and write authoritative data immediately. An active instance receives
`onEnable()`, then `start()` once before its first `tick(deltaSeconds)`. Inactive
entities (including disabled ancestors) pause ticking and receive `onDisable()`;
reenabling calls `onEnable()` without repeating `start()`. Removal/re-attachment also creates a fresh instance when both happen in one synchronous turn. Removal, recursive
entity destruction and orderly shutdown dispose the instance once with
`destroy()` (after `onDisable()` when active). Crashes cannot guarantee cleanup.

`start()` and `tick()` may return promises. A busy instance is skipped without
overlapping calls, and elapsed tick time accumulates. Native operations complete before returning. Hook failures log the component and entity
and stop that instance's ticking. Declared field changes, including nested arrays,
are validated and applied synchronously. Private
state stays local. Component hooks run before global `Engine.on("tick")` handlers.
`Input` and `Time` already describe the current tick when these hooks run; a
parameterless `tick()` can use `Input.isKeyDown("KeyW")` and `Time.deltaSeconds`
directly. Its optional use of the existing `deltaSeconds` argument remains useful
when elapsed time should include skipped async ticks.
Native component handles also support direct field edits and their class helpers.

The editor lists registered classes under Add Component, renders schema-based
fields with defaults/reset controls, ranges, dropdowns and entity/asset selectors,
and refreshes metadata in the background on regaining focus or Reload component
types. The bottom bar reports mod progress and errors; previous types and unsaved
edits remain available until the new types are ready. Restart Play
to load source/schema changes; code hot reload is not provided.

## Component references

Component fields may reference a concrete component directly: `session: RunSession | null = null`.
The inspector selects entities containing that component; script code receives a lazy reference
to its mod-local instance and can call its methods (`this.session?.award(10)`).
`Type.Component(RunSession)` provides the corresponding explicit descriptor. Serialized links
contain both `$entity` and `$component`; scenes, prefabs and clones remap the entity while preserving
the required component type. Missing targets throw on access; forward/cyclic scene links are
validated atomically after instantiation. References cannot call behavior in another mod's runtime
and are not supported in network schemas. See [embedded scripting](../EMBEDDED_SCRIPTING.md).
