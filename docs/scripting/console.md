# `Console`

`Console.register` infers inline argument names and types. Optional arguments may be undefined. Wrap nested declarations in `Console.command({...})` to infer their argument names before inserting them into `subcommands`.

Register developer console commands that users can invoke at runtime.

## `Console.register(spec)`

```ts
Console.register({
  name: "mymod",           // must match [a-z_]+
  description: "My mod commands",
  subcommands: [
    {
      name: "greet",
      description: "Print a greeting",
      args: [
        { name: "name", type: "string", required: true, description: "Name to greet" },
      ],
      handler: ({ name }) => `Hello, ${name}!`,
    },
    {
      name: "count",
      description: "Print a number",
      args: [
        { name: "n", type: "int", required: false, description: "Number (default 42)" },
      ],
      handler: ({ n }) => `Count: ${n ?? 42}`,
    },
  ],
});
```

**`CommandSpec` fields:**

| Field | Type | Description |
|---|---|---|
| `name` | `string` | Command name, must match `[a-z_]+` |
| `description` | `string?` | Shown in `help` |
| `subcommands` | `CommandSpec[]?` | Nested subcommands |
| `args` | `ArgSpec[]?` | Positional arguments |
| `handler` | `(args) => string \| string[] \| Promise<...>` | Called on invocation; return one or more output lines. A node may have both `subcommands` and a `handler` — the handler runs when the node itself is invoked with no matching subcommand token. |

**`ArgSpec` fields:**

| Field | Type | Description |
|---|---|---|
| `name` | `string` | Argument name — used as the key in the handler's `args` object |
| `type` | `"string" \| "int" \| "float" \| "bool" \| "modId" \| "entityId"` | Parsed and validated argument type |
| `required` | `boolean?` | Defaults to `false` |
| `description` | `string?` | Shown in `help <command>` |
| `suggest` | `(current: string) => string[] \| Promise<string[]>` | Optional. Called by the engine to provide autocomplete suggestions as the user types this argument. Receives the current raw text (empty string if nothing typed yet). Return a list of candidate strings; the engine sends the request via IPC and updates the completion dropdown when the promise resolves. Ignored for `modId` and `entityId`, which are completed by the engine. |

Engine-provided argument types work for both built-in and mod commands:

| Type | Completion and validation | Handler value |
|---|---|---|
| `modId` | Prefix matches from the mods loaded on the current runtime side; rejects IDs that are not loaded | `string` |
| `entityId` | Prefix matches from living entities in the current world snapshot; rejects malformed, dead or stale-generation IDs | `string` in `index:generation` format |
| `bool` | Suggests `false` and `true` when no custom suggester is provided; also accepts `1/0` and `yes/no` | `boolean` |

```ts
Console.register({
  name: "target_mod",
  args: [{ name: "target", type: "modId", required: true }],
  handler: ({ target }) => `Selected loaded mod: ${target}`,
});
```

The engine validates arguments before invoking either an engine handler or a mod handler. Invalid IDs produce a console error; no command invocation is sent to the mod. Engine-provided suggestions use current engine state without a mod-side callback or suggestion IPC. Entities can still change after validation, so an entity command should handle an entity disappearing before an asynchronous operation finishes.

The console opens with **F2**. Suggestions are alphabetically sorted, and Up/Down cycles through the entire list. The selected suffix appears as dim preview text; Tab or clicking accepts it, while Enter runs the entered text. Help renders signatures and descriptions on separate, wrapping lines.

The handler receives a `Record<string, string | number | boolean>` where keys are
the `name` fields from the `ArgSpec` list. Missing optional args are absent from
the record (check with `arg in args` or `args.arg ?? default`).

Handlers may return a plain string, a string array (multiple output lines), or a
`Promise` resolving to either. The console shows a "waiting" indicator while a
promise is pending.

Unique root commands use their plain name. When multiple sources register the same
root name, **every** participant is renamed to `<namespace>:<name>`; the plain name
becomes ambiguous and is rejected. Built-ins use `core`, and mod commands use the
mod ID. For example, a mod named `tools` registering `scene` produces `core:scene`
and `tools:scene`, independent of registration order. Subcommand paths stay intact,
and mod handlers/suggesters continue using their original, unqualified paths.
Registering the same root twice within one namespace is a fatal registration error.
In particular, a core mod command that clashes with a built-in prevents the game
from continuing to load, since both would be `core:<name>`.

The built-in `scene load <path>` instantiates any loaded mod's scene using the same
atomic loader as `Scene.loadScene`, without replacing existing entities. For example,
`scene load debug://editor` and `scene load debug://scenes/editor.wscene` load the same
file. It runs on the simulation worker before physics and publishes render updates;
invalid loads report a console error without leaving partial entities. If another
mod registers `scene`, use `core:scene load <path>` instead. The debug mod no longer
registers its own scene loader.
