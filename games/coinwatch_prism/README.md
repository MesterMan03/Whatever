# Coinwatch · Prism

Open [mod.wproject](mod.wproject) in Studio. Select [Coinwatch](../coinwatch/whatever.wproject)
if asked to locate the game. Choose **Play**. Press **Q** or the gamepad's
west button (**X** on Xbox) to switch between Pulse projectiles and Prism
hitscan. The HUD shows the active mode. The console command `prism` also
switches modes.

| Working copy | Effect |
|---|---|
| [ProjectileWeapon.ts](changes/mixin/core/scripts/ProjectileWeapon.ts) | Hooks input, changes the HUD label and wraps the shot function. |
| [coin.png](changes/binary/core/textures/coin.png) | Recolors the coin mint using a binary edit. |
| [sentinel.wprefab](changes/text/core/prefabs/sentinel.wprefab) | Changes sentinel scale using a contextual text edit. |
| [pulse.wprefab](changes/json/core/prefabs/pulse.wprefab) | Changes the projectile texture using a structural edit. |
| [orange.png](changes/replace/core/libraries/whatever_starter/textures/orange.png) | Replaces the starter orange texture with purple. |

Build from the repository root or use **Build mod**.

```sh
target/debug/wmod.exe mod build games/coinwatch_prism --output target/coinwatch_prism.wmod
target/debug/Whatever.exe --project games/coinwatch --user-mod target/coinwatch_prism.wmod
```

To test the working files directly, pass `--user-mod games/coinwatch_prism`.
Use the updated Coinwatch project in this checkout. Older exports can share
its version number while missing the dedicated coin texture or weapon label.
