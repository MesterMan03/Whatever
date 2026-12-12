# Modding a Whatever game

Choose **Create Mod** in Studio. Pick a game’s `whatever.wproject`, give
the mod a unique ID and choose a parent directory outside the game installation.
Use **Open Project** on the resulting `mod.wproject` to resume. Studio remembers
the target locally in `.whatever/game.path`. When moving a workspace to another
machine, select the game again.

A base mod ships with a game. A user mod has the same `mod.toml`, assets and
optional script entry, plus a `mod.wproject`. For example, Prism requires

```toml
version = 1
game = "coinwatch"
game_version = "=0.1.0"
```

A plain version is exact. Semver requirements such as `^0.1.0` are also accepted.
For a universal workspace use `version = 1` and `universal = true` and omit both
game fields. A universal mod can use the engine API and choose a test game at
Play time. It has no fixed Game Assets tree.

Studio opens a game-specific workspace on the target's scene, including your
mod's asset changes. Select an entity in the viewport or hierarchy to inspect
it. The target scene is read-only. Work on your copies in **Files** and use
**Refresh** to reload changes. **Console** is beside Files and opens on a
failed Play or Build. On Windows, hold Shift while clicking Play to use a
separate player window.

## Working on an asset

1. Open **Game Assets** beside **Inspector**. In a game project first select
   the destination base mod in Files. Choose an asset owned by another mod.
   Declare dependencies in `mod.toml` for required mods and their load order.
2. Browse the tree or search by path. Studio reads individual entries directly
   from mounted WPAKs. Select a file to preview it, then right-click to modify.
3. Save your changes to the working file. Repeating the same action opens
   that file again. Keep `changes/original` intact for subsequent builds.
   Click a working file in **Files** to open a tab. For text and structural
   patches, **Changes** highlights removed and added lines against the saved
   baseline, including unsaved edits. Use **Working copy** to edit, **Original**
   to inspect the baseline, and **Open externally** for your system editor.
   **Reload** reads the latest saved file from disk.
4. Use **Changes → Check changes** to resolve client and server content and
   inspect conflicts. Use **Play** to test a workspace without installing it.
5. Choose **Build mod**. Copy the resulting `.wmod` into `mods_user/` beside
   the game's `mods/`. Remove that file to uninstall. Avoid loading the same
   mod ID from both a workspace and an installed package.

| Action | What is applied |
|---|---|
| Replace asset | The complete edited content. A later replacement can supersede earlier edits. |
| Text patch | UTF-8 line edits with surrounding context. Moved lines can still match. Ambiguous matches are rejected. |
| Structural patch | Changes to JSON values, including scene and prefab data. Checks old values and follows named entities by `script_id` when available. |
| Binary patch | Compares compressed costs of copy/insert data, a full payload and, for same-size PNGs, changed pixels. Byte-based forms check the input hash. Pixel patches check the affected colors, so separate regions can compose. |
| Add script mixin | A [decorated handler](SCRIPTING.md#script-mixins) compiled alongside the target script. Adjust its class and method selectors to match the actual source. |

A `core://textures/coin.png` binary edit lives in
`changes/binary/core/textures/coin.png`. Its reference copy lives in
`changes/original/core/textures/coin.png`. The build generates
`changes/built/core/textures/coin.png` and omits both working copies.
Keep the workspace for future edits. A WMOD uses the WPAK archive format
and contains the manifests, compiled patches, mixin source and ordinary mod
content. Game exports compile base-mod changes in the staging tree.

The loader applies modifications in mod load order before scripts start.
When several mods are ready, base mods take priority over user mods.
Explicit dependencies and ordering rules take precedence.
A failed check identifies the conflicting mod or target. Resolve the edit
against the new source before distributing it. **Inspector → Review game update**
checks a new version of the same game and asks before updating compatibility.
Test behavioral changes in Play even after a successful review. Patch inputs,
serialized patches and outputs each have a 64 MiB limit.

## Command line

```sh
wmod mod build games/coinwatch_prism --output target/coinwatch_prism.wmod
wmod pak list target/coinwatch_prism.wmod
Whatever --project games/coinwatch --user-mod target/coinwatch_prism.wmod
```

The CLI build packages the workspace without requiring an installed target.
Use Studio or run the player to verify it against the actual game. Install
only mods you trust with the game’s state. See [runtime policy](SANDBOX.md).
