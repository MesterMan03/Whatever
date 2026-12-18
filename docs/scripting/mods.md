# `Mods`

Use [Message](message.md) to exchange data with another mod at runtime.

## Public mod SDKs

A mod publishes one executable TypeScript file by setting `sdk = "scripts/sdk.ts"`
under `[script]` in `mod.toml`. The provider can omit its startup entry. Consumers
declare the provider in `[dependencies]` and import from `@mods/<id>`. See
[the complete example](../MODDING.md#publish-a-mod-sdk). `Mods.all()` and `Mods.find(id)` expose the mod-relative path as `manifest.script?.sdk`. The SDK executes in its importing VM. Use messages to read state owned by its provider.

## Manifest access

`Mods.all()` returns `ModManifest[]` in load order. `Mods.find(id)` returns a manifest or null synchronously. Legacy `Mods.list()` and `Mods.get(id)` return promises. The latter rejects for an absent ID.

```ts
type ModManifest = {
  id: string
  sides: ("client" | "server")[]
  name: string
  version: string
  description: string
  authors: string[]
  license: string
  dependencies: Record<string, string>
  loadOrder: { after: string[], before: string[] }
  script?: {
    entry: string | null
    client: string | null
    server: string | null
    sdk: string | null
    runtime: string
  }
}
```
