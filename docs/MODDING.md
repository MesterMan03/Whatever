# Modding a Whatever game

To reskin a model or change one tile in a sprite sheet, start with [Replace one asset](COOKING.md#replace-one-asset). The cooker sees your final replacement before assembling texture arrays and sprite pages.

On Windows, install `.wmod` packages in `%LOCALAPPDATA%\<company>\<game-id>\mods`.
Studio shows the resolved folder after building a package. Restart the game to load changes.
For Coinwatch, the folder is `%LOCALAPPDATA%\Gedanken Versichert\coinwatch\mods`.
The sibling `files` folder holds each mod’s private data. Game updates and exports leave both folders alone.

The first native launch copies existing saves from `Whatever/<game-id>/<mod-id>` and
packages and workspaces from the installation’s old `mods_user` or `user_mods` directory.
Existing destination files take priority. Originals remain as backups. Remove packages
from the new folder to uninstall them. Later launches ignore the old folders.

## Create a workspace

Choose **Create a mod…** on the Studio welcome screen. Give it a name and
check the suggested mod ID. Choose **Game specific** and paste the installed
game folder or browse to the folder containing `mods/`. Check the game name and
version. Pick a workspace parent outside the installation and click **Create
mod**. Studio creates a subfolder named after the mod ID.

Use **Open a project…** on the resulting `mod.wproject` to resume. Studio
remembers the target locally in `.whatever/game.path`. When moving the
workspace to another machine, select the game again.

A base mod ships with a game. A user mod has the same `mod.toml`, assets and
optional script entry, plus a `mod.wproject`. For example, Prism requires

```toml
version = 1
game = "coinwatch"
game_version = "=0.1.0"
```

A plain version is exact. Semver requirements such as `^0.1.0` are also accepted.
For a universal workspace use `version = 1` and `universal = true` and omit both
game fields. Universal mods can choose an optional local test game during
creation or from Inspector. This makes installed SDKs available in Dependencies
and enables local checks. The test game stays out of the compatibility
manifest and package. A universal mod has no fixed Game Assets tree.

New workspaces start on **Guide**. It includes a searchable offline API
reference, patching instructions and examples. Switch to the scene tab to
inspect the game, including your mod's asset changes. Game Assets are read-only until you request a patch.
Scenes owned by your mod open directly in the visual editor. The **Tabs**
menu groups your work separately from game previews. Use Ctrl+Tab to switch
tabs, Ctrl+Shift+Tab to go back and Ctrl+W to close a file.

**Console** is beside Files and in the status bar. It opens on a failed Play
or Build. Play always opens a separate window.

## Test scripts without a game window

Open **Console → Test server → Start in Wasm**. Studio saves your work,
checks the project and starts the game's server scripts without graphics or
sound. Enter `help` and press Enter or **Send** to see available commands.
Use the up and down arrow keys to recall commands from this session.
Try your mod's command and check the response in Console. **Stop server**
ends the test. Start again after changing a script. Use **Play** for
client-only code, graphics and live input. Games set to JavaScriptCore also
offer a native test option for trusted mods.

## Publish a mod SDK

In **Mod settings → Scripts & SDK**, choose an existing TypeScript file or
select **Create SDK template** and **Save settings**. The template opens in
a new tab. Edit its exports, then save. Consumers select the provider under
**Dependencies**, save the settings, and use **Copy import** to get started.

Give other authors one stable import path. A mod named `scores` can publish
`scripts/sdk.ts` in `mod.toml`, with or without a startup script.

```toml
[script]
entry = "scripts/index.ts"
sdk = "scripts/sdk.ts"
```

Implement a regular TypeScript module. It can export values, classes, functions,
types, a default export or re-exports. Here the provider keeps a live high
score and the file wraps its message protocol.

```ts
// scores/scripts/index.ts
import { Message } from "@whatever-engine/api";

let high = 100;
Message.onRequest(({ message }) =>
  message === "high" ? { points: high } : undefined,
);
```

```ts
// scores/scripts/sdk.ts
import { Message } from "@whatever-engine/api";

export type Score = { points: number };
export function readHighScore(): Promise<Score> {
  return Message.request("scores", "high", {
    timeoutMs: 3000,
    parse(value) {
      if (value && typeof value === "object" && "points" in value && typeof value.points === "number")
        return { points: value.points }
      throw Error("Invalid score")
    }
  })
}
export const formatScore = ({ points }: Score) => points.toString();
```

The other mod declares `scores` as a direct dependency with a compatible version.
If the provider is a user mod, install its `.wmod` in the game's user mods
folder before opening the consumer. Set a compatible runtime side for both.

```toml
[dependencies]
scores = "^1.0.0"
```

```ts
import { Engine } from "@whatever-engine/api";
import { readHighScore, formatScore, type Score } from "@mods/scores";

let requested = false;
Engine.on("tick", async () => {
  if (requested) return;
  requested = true;
  const score: Score = await readHighScore();
  Engine.log("info", formatScore(score));
});
```

- The SDK runs once per importing VM on first use. Module state belongs to that
  VM. Use `Message` for live provider state. Pure functions need no messages.
- Publish one self-contained `.ts` file. It may import `@whatever-engine/api`
  and the provider's direct `@mods/…` dependencies. Keep private sibling imports
  in the provider's normal scripts. Consumers cannot load private subpaths.
- SDK files retain their TypeScript source in WPAK and WMOD builds. Studio
  updates the ignored `.whatever/tsconfig.sdk.json` paths for VS Code. Refresh
  them manually with `wmod project bind-sdk <directory>`. A custom tsconfig
  must extend that file and avoid overriding its `paths`.
- A mixin uses its author's SDK dependencies but runs in its target VM. Its
  messages therefore originate from the target mod.

## A pair of mods with a shared SDK

Start with two blank mod workspaces named **Beacon** and **Receiver**.
The examples below use the SDK template exactly as Studio generates it.
Give both workspaces the same test game. Receiver can still be universal.

### Publish Beacon

In Beacon, go to **Mod settings → Scripts & SDK**. Select **Create SDK
template**, then **Save settings**. Keep the generated `scripts/sdk.ts`.
Copy this handler into Beacon's `scripts/index.ts`, replacing the starter
comment. Save it, then use **Build mod** and **Build package**. Put
`beacon.wmod` in the test game's user mods folder before opening Receiver.

```ts
import { Message } from "@whatever-engine/api";

Message.onRequest(({ message }) =>
  message && typeof message === "object" && "type" in message && message.type === "status"
    ? { ready: true } : undefined,
);
```

### Call Beacon from Receiver

Open Receiver's **Mod settings → Dependencies**, select `beacon` and save.
The import below matches **Copy import** on that dependency. Replace the
contents of Receiver's `scripts/index.ts` with this example. Save it and
run **Console → Test server → Start in Wasm**. Look for `BEACON_READY true`.

```ts
import { Engine } from "@whatever-engine/api";
import * as api from "@mods/beacon";

let requested = false;
Engine.on("tick", async () => {
  if (requested) return;
  requested = true;
  const beacon: api.Status = await api.status();
  Engine.log("info", "BEACON_READY " + beacon.ready);
});
```

The status type and function come from Beacon's public module. Receiver
waits until its first tick so the provider can register the handler.

## Working on an asset

1. Open **Game Assets** beside **Inspector**. In a game project first select
   the destination base mod in Files. Choose an asset owned by another mod.
   Declare dependencies in `mod.toml` for required mods and their load order.
2. Browse the tree or search by path. Studio reads individual entries directly
   from mounted WPAKs. Select a file to preview, then click **Modify**. A
   right-click on the file also opens the menu. Check the full path if
   multiple results have the same name.
3. For a scene, click **Patch scene**, then edit the hierarchy, inspector and
   transforms as usual. **Save patch** or Ctrl+S writes the differences.
   Reopen the patch from **Changes** to continue. For text and structural
   patches, Studio reconstructs the working copy from the mounted game data
   and your saved edits. **Original** shows the baseline. Ctrl+F finds text
   and Ctrl+H replaces it in editable files.
4. For prefabs, scenes and JSON files, choose **Edit fields**, search for
   the property and **Apply edit**. **All axes** keeps a scale uniform.
   **Browse game assets** inserts a mounted resource path. For a PNG, use
   **Recolor** or **Use game file**. **Compare** shows both images for a
   binary patch. You can also edit externally, then reload.
5. The right-hand **Changes** tab lists your working copies. **Check changes**
   saves edits and checks every mode supported by the game. Expand **Resolved
   changes** for the applied operations. **Remove** keeps a backup in
   `.whatever/removed`. **Undo removal** brings back the last removed edit
   during this session.
6. **Play client** and **Server** each check and preview the chosen mode. A compatible open workspace takes
   precedence over an installed user mod with the same ID. Leave only one
   installed copy of each mod for ordinary play.
7. Choose **Build mod**, review the changes and output path, then click
   **Build package**. Copy the resulting `.wmod` into the user mods folder
   shown by Studio. Remove that file to uninstall. **Build log** opens
   the detailed output in Console.

| Action | What is applied |
|---|---|
| Replace asset | The complete edited content. A later replacement can supersede earlier edits. |
| Text patch | UTF-8 line edits with surrounding context. Moved lines can still match. Ambiguous matches are rejected. |
| Structural patch | Changes to JSON values, including scene and prefab data. Checks old values and follows named entities by `script_id` when available. |
| Binary patch | Compares compressed costs of copy/insert data, a full payload and, for same-size PNGs, changed pixels. Byte-based forms check the input hash. Pixel patches check the affected colors, so separate regions can compose. |
| Add script mixin | A [decorated handler](scripting/mixins.md) compiled alongside the target script. Select a method or named function, choose when to run it and click **Create mixin**. |

A patch for `core://scripts/index.ts` lives in
`changes/patch/core/scripts/index.ts`. This file contains encoded operations.
Edit it through Studio. No extra original or complete edited copy is needed.
A packaged mod contains the corresponding `changes/built` entry. Older workspaces
with paired files under `changes/original` and `changes/text`, `json` or `binary`
remain readable. Keep those older pairs together.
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

## Try the Coinwatch example

Start a game-specific mod for Coinwatch. You can make four changes without
writing any code.

1. Find `sentinel.wprefab`. Create a **Text patch**. In **Edit fields**
   search for scale, keep **All axes** on and enter `1.25`. Check the
   three changed coordinates and save.
2. Open `pulse.wprefab` and choose **Structural patch**. Edit its texture,
   browse game assets and choose `pink.png`. Apply the edit and save.
3. Search for `coin.png`. Select the one under `core / assets/textures`.
   The other file is a HUD sprite. Create a **Binary patch**, then use
   **Use game file** to choose `mint.png`. Compare the colors and save.
4. Right-click `textures/orange.png` in the starter library. Choose
   **Replace asset**, use `purple.png` as its source and save.

For a fifth change, preview `ProjectileWeapon.ts`. Choose **Modify → Add
script mixin**, select `fireProjectile(options)` and **Wrap call**. Create
the mixin. The generated wrapper passes through to the game until you edit
it. See **Guide → Mixins** for the other hook points. In the Pulse Lab replay,
a tick hook listens for Q or the west controller button. One wrapper keeps
the original projectile path or resolves an instant hit. A return hook
updates the name shown on screen. The `prism` command switches modes in a
headless player too.

### Pulse Lab mixin

For Coinwatch 0.1.0, use **Copy code** here. Return to your new
`ProjectileWeapon.ts` mixin in **Files**, select the entire generated stub,
paste and save. Leave the game source read-only. Use **Check changes** in
the Changes panel, then **Console → Test server → Start in Wasm**. Send
`prism` twice to see both mode names. Stop the server before using **Play**
to try Q or the west controller button.

```ts
import {
  At,
  Console,
  Inject,
  Input,
  Mixin,
  Physics,
  Time,
  Wrap,
  type MixinContext,
  type WrapContext,
} from "@whatever-engine/api";
import type { ShotOptions } from "@game/core/scripts/ProjectileWeapon";
import { emit, playing, resolve, run } from "./session.ts";

const keys = Input.defineActions({
  switchMode: Input.button(Input.key("KeyQ"), Input.padButton("west")),
});
let instant = false;
let switchedAt = -1;

function swap() {
  instant = !instant;
  return instant ? "Prism hitscan" : "Pulse projectile";
}
Console.register({
  name: "prism",
  description: "Switch between Pulse and Prism (Q or west button)",
  handler: swap,
});

@Mixin("ProjectileWeapon")
export class SwitchMode {
  @Inject("tick", At.HEAD)
  static handleKey() {
    if (keys.switchMode.wasPressed && switchedAt !== Time.tickNumber) {
      switchedAt = Time.tickNumber;
      swap();
    }
  }
}

@Mixin("")
export class PulseLab {
  @Inject("weaponName", At.RETURN)
  static label(ctx: MixinContext) {
    ctx.returnValue = instant ? "PRISM / HITSCAN" : "PULSE / PROJECTILE";
  }

  @Wrap("fireProjectile")
  static async fire(ctx: WrapContext<unknown, { options: ShotOptions }, Promise<void>>) {
    if (!instant) return ctx.next();
    const shot = ctx.args.options;
    const world = resolve(shot.world);
    const session = shot.session;
    if (!world || !playing(session)) return;
    const generation = run(session)?.generation;
    emit(session, { type: "fired" });
    const hit = Physics.world(world).castRay(shot.origin, shot.direction, {
      maxDistance: shot.range,
      excludeBody: resolve(shot.owner) ?? undefined,
      flags: Physics.QueryFilterFlag.EXCLUDE_SENSORS,
    });
    if (!playing(session) || run(session)?.generation !== generation) return;
    if (hit) {
      emit(session, {
        type: "damage",
        target: hit.body?.id ?? hit.collider.id,
        amount: shot.damage,
      });
    }
    emit(session, {
      type: "projectileEnd",
      reason: hit ? "collider" : "range",
      distance: hit?.distance ?? shot.range,
    });
  }
}
```

The tick hook switches modes at most once per simulation tick. The return
hook changes the HUD label. In projectile mode the wrapper calls `ctx.next()`
so Coinwatch handles the shot. In instant mode it reuses the game's events
and checks that the same run is still active before applying the ray hit.

## Command line

With the Windows editor MSI installed, you can also [browse a built mod in File Explorer](PACKING.md#windows-file-explorer) by double-clicking its `.wmod` file.

```sh
wmod mod build games/coinwatch_prism --output target/coinwatch_prism.wmod
wmod pak list target/coinwatch_prism.wmod
Whatever --project games/coinwatch --user-mod target/coinwatch_prism.wmod
```

The CLI build packages the workspace without requiring an installed target.
Use Studio or run the player to verify it against the actual game. Install
only mods you trust with the game’s state. See [runtime policy](SANDBOX.md).
