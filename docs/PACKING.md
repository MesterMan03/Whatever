# WPAK game content

A WPAK file stores distributed mod files. Packing changes their physical location. Mod IDs, VFS URIs, dependency order, explicit overrides and script import paths stay the same. For example, an entry owned by `core` with path `assets/meshes/bean.obj` still resolves as `core://meshes/bean.obj` when the asset root is `assets`. Scripts remain raw source and use the embedded compiler. A `.wasset` is a separate format for importing editable asset libraries.

## Export and routing

The editor’s game build and `wmod package` pack the selected mods in the export staging directory. An exported `whatever.wproject` has `packed = true` under `[build]`. The player opens the required build catalog at `packs/manifest.json`. Every mod keeps its root `mod.toml` loose. Core’s `meta.toml` also stays loose. The launcher, native libraries and branding retain their normal deployment paths. Source projects remain editable.

Files with the same destination across mods share one archive. The built-in rules use the final extension, ignoring ASCII case. Empty categories produce no archive. A routing category does not add engine decoder support for its extensions.

| Archive | Extensions |
|---|---|
| `scripts.wpak` | ts, tsx, mts, cts, js, jsx, mjs, cjs |
| `audio.wpak` | wav, ogg, oga, opus, mp3, flac, aac, m4a, aiff, aif |
| `models.wpak` | obj, mtl, gltf, glb, fbx, dae, stl, ply, mesh |
| `textures.wpak` | png, jpeg, jpg, webp, bmp, gif, tga, tif, tiff, ico, dds, ktx, ktx2, hdr, exr, svg, avif |
| `scenes.wpak` | wscene |
| `prefabs.wpak` | wprefab |
| `shaders.wpak` | wgsl, glsl, vert, frag, hlsl, spv |
| `fonts.wpak` | otf, ttf, woff, woff2 |
| `misc.wpak` | All remaining files, including JSON, binary sidecars, and extensionless files |

### Override the defaults

Omit `[packing]` for the defaults. In a mod’s `mod.toml`, use ordered rules on **mod-relative filenames**, including the physical asset directory. Matching is case-sensitive. `*` stays within a path component, and `**` as a component matches recursively. The first matching rule wins. Use a pack name without the extension, or the boolean `false` to leave a file loose.

```toml
[packing]
mode = "custom"

[[packing.rules]]
include = ["assets/textures/editable/**"]
pack = false

[[packing.rules]]
include = ["assets/textures/**", "assets/models/**/*.bin"]
pack = "vehicles"
```

Omitting `default_pack` keeps the built-in extension rules for everything unmatched. Setting `default_pack = "vehicles"` under `[packing]` sends all unmatched files to that pack. `mode = "none"` leaves the whole mod loose and cannot be combined with routing rules or a default pack. Bootstrap manifests always stay loose. Mod routing cannot bring an excluded mod back into a build.

## wmod commands

```sh
wmod pak plan games/physics_demo
wmod package games/physics_demo --output dist/PhysicsPlayground
wmod pak pack games/physics_demo --output dist/PhysicsContent
wmod pak info dist/PhysicsContent/packs/models.wpak
wmod pak mods dist/PhysicsContent/packs/models.wpak
wmod pak list dist/PhysicsContent/packs/models.wpak --mod core
wmod pak verify dist/PhysicsContent/packs/models.wpak
wmod pak extract dist/PhysicsContent/packs/models.wpak --mod core --output recovered-models
wmod pak unpack dist/PhysicsContent --output editable-playground
```

`package` includes the player. `pak pack` produces a content-only project readable by a matching player via `--project`. `pak extract` writes `<output>/<mod-id>/<mod-relative-path>` for one archive. `pak unpack` reconstructs a project with its selected mods from all packs and loose files. It does not reconstruct excluded mods, editor caches, or a previous version of source files. Use a new destination with an existing parent directory.

## WPAK binary format v1

The archive contains a 64-byte header, consecutive payload chunks, and a UTF-8 JSON index at EOF. All binary integers are unsigned and little-endian. Offsets are absolute from the first byte of the file. The format version is independent of the engine release.

| Byte range | Encoding | Meaning |
|---|---|---|
| 0–3 | Four bytes | ASCII `WPAK` (`57 50 41 4b`) |
| 4–7 | u32 | Format version, exactly 1 |
| 8–15 | u64 | Offset of the first index byte |
| 16–23 | u64 | Index length in bytes |
| 24–55 | 32 raw bytes | SHA-256 of the exact on-disk index bytes |
| 56–63 | Eight zero bytes | Reserved |

The index is an array of file entries. Each entry contains an `owner` mod ID, UTF-8 mod-relative `path`, uncompressed `size` (u64), and a `chunks` array in logical file order. Each chunk has an absolute `offset` (u64), `stored` and `raw` lengths (u32), a `deflated` boolean, and `sha256` as 64 lowercase hex characters over the **uncompressed chunk bytes**. An empty file has size zero and an empty chunk array. A reader must preserve integer precision above 2⁵³.

With `deflated = true`, the stored bytes are one independent raw DEFLATE stream. With `false`, the bytes are stored verbatim and the two lengths must match. The writer splits files into chunks of up to 262144 bytes and uses compression only when it reduces size. It sorts entries by owner and path, emits no timestamps, and uses no shared chunks. Repeated builds with identical inputs and the same writer produce identical archives.

### Worked archive

A one-file archive containing the three ASCII bytes `abc` at `core/hello.txt` has payload bytes `61 62 63` at offset 64. Its index starts at offset 67. The following **single line without a trailing newline** is 183 bytes.

```json
[{"owner":"core","path":"hello.txt","size":3,"chunks":[{"offset":64,"stored":3,"raw":3,"deflated":false,"sha256":"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"}]}]
```

The index digest is `1016916c661889a011b74972248ad35c511e9a790cfc79db7d5ff033ab8c429d`. Total archive length is 250 bytes. A build containing this as its only pack would have the following catalog.

```json
{"version":1,"packs":{"misc":"1016916c661889a011b74972248ad35c511e9a790cfc79db7d5ff033ab8c429d"}}
```

### Reader and extractor requirements

- Require a supported version, zero reserved bytes, an index at or after byte 64, and an index end equal to the file length. Check offset arithmetic for overflow. The v1 reader limits the index to 32 MiB and the build catalog to 1 MiB.
- Chunk extents are consecutive in index traversal order, starting at byte 64 and ending at the index. Reject gaps, overlaps, zero-length chunks, stored sizes above raw sizes, raw sizes above 262144 bytes, and per-file size sums that disagree with the index.
- Require portable relative paths with forward slashes. Reject empty, current and parent components, control characters, Windows-reserved filenames, trailing dots or spaces, and path or file/directory collisions, including case collisions. Mod and pack identifiers use lowercase ASCII letters, digits, underscores and hyphens. The v1 reader limits identifiers to 128 bytes and paths to 4096 bytes and 64 components.
- Verify the index digest before accepting entries and the build catalog’s expected index digest before mounting an archive. Bound decompression by the declared raw size and verify the resulting length and hash before returning chunk data. `wmod pak verify` checks every chunk, while the player verifies payload chunks on read.
- An archive cannot supply a bootstrap manifest or introduce a mod by itself. A duplicate packed filename across archives is an error. Packing order grants no override priority. These checks detect damage and mismatched builds. WPAK v1 provides neither encryption nor publisher signatures.
