# Runtime and SDK imports

By default, each scripted mod runs in an isolated QuickJS Wasm instance.
Trusted macOS, iOS, Windows x64, Xbox and Android builds can use JavaScriptCore instead.
Both backends use the same SDK. The embedded TypeScript compiler transforms distributed JS/TS/JSON source
on the destination machine without a development toolchain. Native SDK calls execute
synchronously against authoritative engine state.

```ts
import { Engine, Input, Time, Window, File, Scene, EntityRef, Physics, Mods, Message, Console, Audio } from "@whatever-engine/api";
```

The engine embeds the API and resolves `@whatever-engine/api` before mod code.
Leave this import external in mod bundles; npm installation is only for editor
types. Local JS/TS/JSON modules must remain inside the current mod. Package imports,
host built-ins and external URLs are denied. See [runtime policy](../SANDBOX.md).

See [script entries](sides.md) for client and server setup and [Engine](engine.md) for event handlers.
