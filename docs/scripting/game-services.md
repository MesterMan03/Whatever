# Game services

Put store identifiers in `whatever.wproject` once. iOS and Mac App Store share Game Center settings. Mac Standalone and Steam use the Apple bundle ID and omit Game Center. The client entry for `core` can then award an achievement or post a score with the same code on Steam and Game Center. This example uses a lower-is-better board measured in milliseconds. Configure both stores with that scoring rule.

```toml
[platform.steam]
app_id = 123456

[platform.steam.achievements]
first_win = "ACH_WIN"

[platform.steam.leaderboards]
fastest = "FAST"

[platform.apple]
bundle_id = "com.example.runner"
game_center = true

[platform.apple.achievements]
first_win = "runner.firstWin"

[platform.apple.leaderboards]
fastest = "runner.fastest"
```

```ts
import { Achievements, GameServices, Leaderboards } from "@whatever-engine/api";

// Call once after saving a completed run locally.
export function wonRace(elapsedMs: number) {
  if (!GameServices.ready) return;
  Achievements.unlock("first_win");
  Leaderboards.submit("fastest", Math.round(elapsedMs));
}

// A results screen can read these again on a later tick.
export function results() {
  return {
    medal: Achievements.status("first_win"),
    upload: Leaderboards.status("fastest"),
  };
}
```

Only a client’s `core` can use the native `game_services` operation. The engine resolves keys against the active store and pumps callbacks. Scripts never handle login credentials, raw account identifiers or SDK handles. A key can be exclusive to one store. Missing mappings, other mods, servers, unsupported targets and clients without a provider get `"unavailable"` for state and `false` for actions. Gameplay and local saves can continue offline. There is no disk queue or automatic replay after sign-in. Keep retries tied to the same player.

| API | Meaning |
|---|---|
| `GameServices.provider` | `GameProvider` is `"steam"`, `"gameCenter"` or `"none"`. |
| `GameServices.status`, `GameServices.ready` | `GameServiceStatus` is `"unavailable"`, `"loading"`, `"signedOut"` or `"ready"`. The boolean checks for `"ready"`. Reread it when opening a menu or returning from the background. |
| `Achievements.status(key)` | `AchievementStatus` is `"unavailable"`, `"loading"`, `"locked"`, `"pending"`, `"unlocked"` or `"failed"`. Game Center may still be loading achievements after login. |
| `Achievements.unlock(key)` | Returns true for an accepted, pending or already earned unlock. Wait for `"unlocked"` before showing a confirmed store reward. |
| `Achievements.show()` | Requests the current store’s achievements panel. |
| `Leaderboards.submit(key, score)` | Accepts a signed 32-bit integer and returns true if queued. Only one upload can be in flight across all boards. Steam uses KeepBest and allows ten uploads per ten minutes. Submit on results, never each tick. |
| `Leaderboards.status(key)` | `SubmissionStatus` is `"unavailable"`, `"idle"`, `"pending"`, `"submitted"` or `"failed"` for this session. A successful upload can leave the personal best unchanged. |

Use the shared panel for the achievements button. Use a provider-specific call for features that belong to one store. Calls for an inactive provider return false. Opening a panel needs a fresh, focused player press. One press can request only one panel or external link.

```ts
import { Achievements, GameCenter, GameServices, Steam } from "@whatever-engine/api";

export function onMedalsPressed() {
  return Achievements.show();
}

export function onSocialPressed() {
  if (GameServices.provider === "steam") {
    return Steam.overlayEnabled && Steam.openOverlay("friends");
  }
  return GameCenter.showDashboard();
}

export function menuChanged(visible: boolean) {
  if (GameServices.ready) GameCenter.setAccessPointVisible(visible);
  return Steam.isSteamDeck;
}
```

`Steam.openOverlay` accepts `"friends"` or `"community"`. `Steam.overlayEnabled` and `Steam.isSteamDeck` are live booleans. `GameCenter.setAccessPointVisible` controls the system shortcut independently of the dashboard. For example, show it while paused and hide it during a race. Game Center clears pending requests and cached results on account change.

Use 1–96 ASCII letters, digits, dots, underscores or hyphens per key. Quote TOML keys containing dots. Store IDs must fit 127 UTF-8 bytes and be unique within a store and category. See [setting up the stores](../EXPORTS.md#steamworks-and-game-center).
