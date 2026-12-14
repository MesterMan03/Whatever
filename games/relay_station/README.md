# Relay Station

A robot arm transfers a glowing cell between docks. A rotating monitor reports the transfer progress, then nine lights come on as the relay reaches 100%. The 17-second sequence runs automatically and repeats.

Recorded on Windows with [Whatever Engine 0.13.2 at 87b8a8c](https://github.com/MesterMan03/Whatever/commit/87b8a8cbc291e8c7fc3d64cb105d79540fcdd479) for [PR #13](https://github.com/MesterMan03/Whatever/pull/13).

## Run the project

Extract the whole folder. Open `whatever.wproject` in Whatever Studio 0.13.2 and press Play. The client script builds the scene when the game starts, so the editor viewport may initially appear empty.

Alternatively, from the extracted project directory, run the matching desktop player with `--project .` using the path to your built player. For example, in PowerShell with a release build in a sibling engine checkout, run

```powershell
..\Whatever\target\release\Whatever.exe --project .
```

All meshes are included. The player runs the scripts directly. No package installation is necessary.

## Follow one transfer

Start in [client.ts](mods/core/scripts/client.ts). Search for the following calls as the cycle runs.

| Time | Code | What to look for |
| --- | --- | --- |
| 0–3 s | `rig.twoBone` | The wrist target moves down toward the cell. The pole guides the elbow and the orientation keeps the gripper level. |
| 3–8 s | `rig.socket` | The script copies the solved transforms to separate rigid meshes. The cell and its point light follow the same scripted path. |
| 5–10 s | `cycle.update` | The display rotates on a separate animation track. Its child mesh carries a 600 × 400 panel rendered at twice that resolution. |
| 10–13 s | `lights.forEach` | Each strip becomes visible and its point light illuminates the wall. The [lit shader](mods/core/assets/lit.wgsl) evaluates nearby lights using the engine’s clustered lighting API. |
| 13–17 s | `settings.active` | The panel shows the final status, then the scene resets for another transfer. |

## Try a change

* Edit `station` or `active` in [settings.cjs](mods/core/scripts/settings.cjs) and restart the player. The TypeScript entry point imports both named and default CommonJS exports.
* Change the yaw angles in the `display` track to turn the monitor. The panel and its progress bar move with the mesh. The version label stays in screen space.
* To modify the geometry, edit [tools/models.mjs](tools/models.mjs) and run `bun tools/models.mjs` from the project directory. This optional step overwrites the GLB meshes in `mods/core/assets`. Back up any hand-edited meshes first.

The explanatory captions in the video were added during editing. The monitor text and version label are part of the running game.

## Credits

The shaders are based on Whatever Engine’s Apache-2.0 starter shaders. The lit shader adds emissive surfaces and contact shading and adjusts specular highlights. See [LICENSE](LICENSE).
