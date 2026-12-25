# `File`

Sandboxed per-mod file I/O. Paths must not contain `..`. Files are stored in a
mod-specific directory managed by the engine. On Windows, this is
`%LOCALAPPDATA%\<company>\<game-id>\files\<mod-id>`. Other native platforms use
their local data directory. PNG captures use the same path. The sibling `mods`
folder accepts user packages and is outside the File API sandbox.

Core’s `[game].company` supplies the folder name. If omitted, the first `[mod].authors`
entry is used. An empty author or the reserved company name `Whatever` selects
`Whatever Games`. Keep the company and game ID stable between releases.

[Web builds](../WEB.md#runtime-contents) use one Base64-encoded `localStorage` key per file, scoped to the game and mod on that origin. Both write methods replace a single item. A full store rejects the write. When storage access is blocked at startup, files last only for the current page session. Assets come from the separate read-only bundle.

## `File.write(path, data)` → `Promise<void>`

Write a UTF-8 string to a sandboxed file. Both write methods send the text directly to the host. On desktop this avoids generating an intermediate Base64 copy of a large save in the script VM.

```ts
await File.write("save.json", JSON.stringify(state));
```

## `File.read(path)` → `Promise<string>`

Read a sandboxed file and return its contents as a UTF-8 string. Rejects if the
file does not exist.

```ts
const data = await File.read("save.json");
```

## `File.list(directory, directories = false)` → `Promise<string[]>`

List regular files directly under a relative directory in the mod's private storage.
Pass `true` as the second argument to list immediate subdirectories instead.
Names are sorted, omit the directory prefix and skip links and non-portable names. A missing directory gives an empty array. Invalid paths
and other I/O errors reject the promise.

```ts
const worlds = await File.list("saves", true);
const files = await File.list("saves");
for (const name of files) {
  if (name.endsWith(".json")) await File.read("saves/" + name);
}
```

## `File.delete(path)` → `Promise<void>`

Delete a sandboxed file.

See [application lifecycle and saves](engine.md#application-lifecycle-and-saves) for suspend events and atomic writes.
