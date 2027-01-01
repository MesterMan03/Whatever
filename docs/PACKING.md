# WPAK game content

`wmod pak pack` and `wmod package` accept `--pre-cook`. The optional [cooked asset cache](COOKING.md#verification-and-distribution) lives under `packs/cooked/` next to the ordinary WPAK files. The game can regenerate it from the resolved sources. Encrypted exports omit this directory.

A WPAK file stores distributed mod files. Packing changes their physical location. Mod IDs, VFS URIs, dependency order, explicit overrides and script import paths stay the same. For example, an entry owned by `core` with path `assets/meshes/bean.obj` still resolves as `core://meshes/bean.obj` when the asset root is `assets`. Scripts remain raw source and use the embedded compiler. A `.wasset` is a separate format for importing editable asset libraries.

## Windows File Explorer

Install the Windows editor MSI and double-click a `.wmod` or unencrypted `.wpak` in File Explorer. A mod opens at its root, alongside `mod.toml`. A game pack groups files by mod ID. For example, open `scripts.wpak` and follow `core → scripts` to find `index.ts`. Details view shows the uncompressed file sizes.

Explorer uses the Windows icon for each file extension. Browsing reads only the archive index. Double-click a file to open a verified, read-only copy in its associated app. If there is no association, Windows asks which app to use. Right-click for **Open with…** or **Open as text**. The latter is useful for TypeScript when Windows treats `.ts` as video. Executable files and common script types get a `.txt` suffix for viewing.

Drag files and folders into a Windows folder, press **Ctrl+C** and paste there, or right-click and choose **Copy** or **Copy to folder…**. Multi-selection keeps subfolders and original names. The destination copies are independent. Explorer refuses moves, cuts, renames, deletions and drops into the archive. For paths of 260 UTF-16 units or more, open a deeper folder before copying or use the CLI.

Each open creates a separate folder under `%TEMP%\Whatever Archive Views`. Edits never go back to the archive. Use **Save As** outside the temporary folder to keep changes. Opening another file removes eligible copies older than a day.

Close and reopen the archive after rebuilding it. Use [the CLI](#wmod-commands) to verify payloads, extract files, or open [password-protected packs](#password-protected-test-builds). Explorer also limits directory metadata to a 64 MiB budget for very large trees.

The portable ZIP and game exports leave file associations alone. Uninstalling the editor MSI removes the extension.

## Export and routing

The editor and `wmod package` stage only the selected mods. Native games discover them from `mods/*/mod.toml` and read game identity and launch settings from `mods/core/mod.toml`. The existing `packs/manifest.json` catalog carries pack digests, the build number, platform settings and the encryption requirement. Game exports omit `whatever.wproject` and ignore stray copies at launch. Source projects still use it for editor previews and build selection. The separate `wmod pak pack` command retains a project file for authoring and unpacking.

Once the packer has written the archives, it drops empty directories under the staged `mods/` tree. Loose content keeps its original path. This step leaves the source project and the user’s local mods folder alone. The launcher, native libraries and branding retain their normal deployment paths. Source projects remain editable.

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
include = ["assets/textures/baked/**/*.bin"]
pack = "vehicles"
compress = false

[[packing.rules]]
include = ["assets/textures/**", "assets/models/**/*.bin"]
pack = "vehicles"
```

Omitting `default_pack` keeps the built-in extension rules for everything unmatched. Setting `default_pack = "vehicles"` under `[packing]` sends all unmatched files to that pack. `mode = "none"` leaves the whole mod loose and cannot be combined with routing rules or a default pack. Bootstrap manifests always stay loose. Mod routing cannot bring an excluded mod back into a build.

Set `compress = false` on a named rule to store matching files verbatim in that archive. The default `true` tries DEFLATE independently for each chunk and keeps the smaller representation. The example stores baked texture buffers uncompressed alongside other vehicle assets in the same WPAK. Check the first matching rule with `wmod pak plan`. Forced storage appears as a trailing `stored` column. A loose rule (`pack = false`) cannot specify `compress`.

Checksums, encryption settings and virtual paths are independent of compression. Both existing archive versions support stored chunks. A standalone WMOD applies the compression choice while keeping all its content in one file.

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

## Password-protected test builds

In **Project & Build Settings**, enable **Password-protect game packs**, then choose **Build Game**. Enter and confirm a passphrase when asked. Only the preference (`[build]` with `encrypt_packs = true`) is saved in the project. Every protected export asks for its own password. Disabling the checkbox returns future exports to v1.

From the CLI, use `wmod package <project> --encrypt --output <directory>` for a game or `wmod pak pack <project> --encrypt --output <new-directory>` for content alone. The flag applies to this invocation. `wmod pak plan <project> --encrypt` previews protected routing. In protected builds, paths normally marked loose by a mod go into the default extension pack. Custom named pack destinations still apply.

The player detects encrypted archive headers when opening the catalog and asks once for the game's password before loading mods. Client builds open an animated loading screen while opening packs, preparing mod scripts and building the first scene. The Windows branded launcher uses a masked graphical dialog even when the child process has a hidden console. Gameplay and camera diagnostics start with the first simulation snapshot. Linux desktop dialogs use Zenity or KDialog. Terminal launches can use the masked terminal prompt. For automation or a headless server, pass `--password-stdin` and pipe one UTF-8 line from a secret provider. The remaining stdin stream is available for server commands. The same option works for package, pack, project check, and archive inspection, verification, extraction and unpacking. Avoid putting the password in command arguments or shell history.

**What a leaked build reveals.** The encrypted files include scripts, scenes, models and other distributed mod content. The launcher, branding, pack catalog and mod manifests, pack names, sizes and directory layout remain visible. Use a long, unique passphrase and send it separately. Anyone with the build can guess passwords offline. Anyone who knows the password can unpack it, and an unlocked game has access to plaintext in memory. This feature provides neither DRM nor publisher authentication. It does not protect the source checkout, backups or the build machine's temporary staging tree. There is no password recovery. Rebuild from source to change the password.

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

The index digest is `1016916c661889a011b74972248ad35c511e9a790cfc79db7d5ff033ab8c429d`. Total archive length is 250 bytes. A content-only project from `wmod pak pack` with this single pack has the following catalog.

```json
{"version":1,"packs":{"misc":"1016916c661889a011b74972248ad35c511e9a790cfc79db7d5ff033ab8c429d"}}
```

A native game export also includes a top-level `runtime` object, for example `{"build_number":1,"platform":{},"encrypt_packs":false}`. Older catalogs without this object still mount using default platform settings and no build number.

### Reader and extractor requirements

- Require a supported version, zero reserved bytes, an index at or after byte 64, and an index end equal to the file length. Check offset arithmetic for overflow. The v1 reader limits the index to 32 MiB and the build catalog to 1 MiB.
- Chunk extents are consecutive in index traversal order, starting at byte 64 and ending at the index. Reject gaps, overlaps, zero-length chunks, stored sizes above raw sizes, raw sizes above 262144 bytes, and per-file size sums that disagree with the index.
- Require portable relative paths with forward slashes. Reject empty, current and parent components, control characters, Windows-reserved filenames, trailing dots or spaces, and path or file/directory collisions, including case collisions. Mod and pack identifiers use lowercase ASCII letters, digits, underscores and hyphens. The v1 reader limits identifiers to 128 bytes and paths to 4096 bytes and 64 components.
- Verify the index digest before accepting entries and the build catalog’s expected index digest before mounting an archive. Bound decompression by the declared raw size and verify the resulting length and hash before returning chunk data. `wmod pak verify` checks every chunk, while the player verifies payload chunks on read.
- An archive cannot supply a bootstrap manifest or introduce a mod by itself. A duplicate packed filename across archives is an error. Packing order grants no override priority. These checks detect damage and mismatched builds. WPAK v1 provides neither encryption nor publisher signatures.

## WPAK binary format v2 (password-protected)

Version 2 retains the v1 entry schema and compression rules. The 64-byte header has the following layout.

| Bytes | Meaning |
|---|---|
| 0–3 | ASCII `WPAK` |
| 4–7 | Little-endian u32 version 2 |
| 8–15 | Little-endian u64 offset of the encrypted index |
| 16–23 | Little-endian u64 length of the encrypted index, including its 16-byte tag |
| 24–39 | Fresh 16-byte salt from the operating system RNG for this archive |
| 40–63 | Reserved, all zero |

Derive a 32-byte archive key with PBKDF2-HMAC-SHA-256, 600,000 iterations, the salt and the exact UTF-8 bytes of the password. Password input preserves spaces and performs no Unicode normalization. New salts make repeated exports produce different ciphertext even with identical inputs and password. The work factor follows the [OWASP PBKDF2 guidance](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html#pbkdf2).

Use ChaCha20-Poly1305 (IETF, 96-bit nonce) for each record, appending its 16-byte authentication tag. Each nonce starts with four zero bytes followed by a little-endian u64. For a payload chunk that integer is its absolute file offset, and the associated data is the exact eleven ASCII bytes `WPAK2 chunk`. For the index the integer is `u64::MAX`, and the associated data is the entire 64-byte header. Chunk offsets count tags. Each index entry's `stored` length excludes the tag.

The build catalog stores the lowercase SHA-256 digest of the on-disk encrypted index including its tag. Verify the header, extents and index authentication before parsing entry paths. Authenticate each requested chunk before decompressing or releasing its bytes. The authenticated index has the same 32 MiB plaintext limit as v1. The player decrypts in memory and skips the disk-backed script compilation cache for mods with encrypted files.

### Interoperability fixture

This complete archive, encoded as Base64, contains the v1 worked example's `core/hello.txt` with the bytes `abc`. Its password is `format test only`. The salt is the ascending sequence 0 through 15 for this fixture only. It was generated independently using Node's OpenSSL implementation.

```base64
V1BBSwIAAABTAAAAAAAAAMcAAAAAAAAAAAECAwQFBgcICQoLDA0ODwAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAOlmAf5Hv5VidupXoCaUVQrFfb81RcXbjmxG8zA9xs+Cok/RenxLGHnyVi83HcTlvdys14ws1rqz9xSxBRMlol3JpeQRQUXcrLyqJuXMJZkzwpL6kgt8VOmhKuKH6WvvbUGhM6fiSGYJ6SvGVdQqXhe9Paqs8wGyDqqZGWE2vly+SwregZrlJXF+oqU+WhYkLOFuoiOTS0Yua3FGF8B3qkkhYocI8ofA1BxBTKcJiY9ZmP3/MEs7L9mtjgvefNIj4UZd0w/TI91OwnUsV93HhoxBbVzwg10YZR4s
```


## Bundled script cache

Unencrypted desktop, mobile and Xbox game exports include `script-cache/<mod-id>.wsc` beside the ordinary packs. For a content-only development package, pass `--script-cache` to `wmod pak pack`. The player checks the compiler, module format, linked SDKs, edited sources and payload before using the bundled JavaScript and component definitions. A missing or stale entry triggers compilation for the affected mod. This allows a local extension to change a script or replace an SDK without repackaging the game.

The cache contains readable code. Encrypted game exports skip it and `wmod pak pack` rejects combining encryption with `--script-cache`.
