# `Discord`

The core mod can set the game's playing activity through the [Discord desktop RPC protocol](https://docs.discord.com/developers/topics/rpc). This integration uses local IPC. It has no SDK, browser login, token, overlay or friends list.

## Community invites

`Discord.openInvite(code: string): boolean` asks the browser to open a server invitation. Pass only the case-sensitive invite code, with 2–64 ASCII letters, digits, hyphens or underscores. The engine builds the fixed `https://discord.gg/` destination. For example, call `Discord.openInvite("mycommunity")` from a menu button's activation handler. Opening the link leaves joining up to the player.

This works independently of Rich Presence on desktop and web. Only the core mod can make one request during a focused tick with a new pointer, key or gamepad button press. It returns false for unsupported platforms including Xbox, servers, background input, scripted steps, invalid codes and calls without a fresh press. A true result indicates a browser request. An embed may still block it, so display the invite address too.

## Rich Presence

In **Project & build settings → Build → Discord**, enter the application's public ID. To edit `whatever.wproject` directly, add this optional table with your own quoted decimal ID.

```toml
[platform.discord]
application_id = "123456789012345678"
```

Leave the field empty to disable it. Only a configured desktop client running the core mod can publish. Servers, web builds, Xbox, unconfigured games and other mods return `false` for all four Rich Presence operations. The game launches and runs with Discord closed.

When several desktop clients are open, the engine connects to the first local Discord socket it can open, starting with `discord-ipc-0`. It publishes to one client at a time. If the activity appears on the wrong account, exit the competing client and leave the desired client running. The engine reconnects and sends the current activity again. Also check that the target account allows activity sharing.

```ts
import { Discord, Engine } from "@whatever-engine/api";

Engine.on("init", () => {
  if (Discord.available) {
    Discord.setActivity({
      details: "Exploring the observatory",
      state: "Chapter one",
      largeImage: "observatory",
      largeText: "Observatory",
      buttons: [
        { label: "Game page", url: "https://example.org/game" },
        { label: "Community", url: "https://example.org/community" },
      ],
      startTimestamp: Date.now(),
    });
  }
});
```

- `Discord.available: boolean` indicates that the caller can queue a presence update.
- `Discord.connected: boolean` indicates that the desktop app has completed its local handshake. A disconnected client can still queue an update.
- `Discord.setActivity(activity: DiscordActivity): boolean` replaces the desired activity. A true result means the request was accepted locally. Visibility depends on Discord and the player's privacy settings.
- `Discord.clearActivity(): boolean` discards pending updates and clears the displayed activity. The engine also clears it on shutdown or core termination.

Every `DiscordActivity` field is optional. Provide at least one field. An invalid activity throws for an enabled caller.

| Fields | Type | Meaning |
| --- | --- | --- |
| `details`, `state` | `string` | Each has 1–128 printable characters. Keep private information out of public activity text. |
| `largeImage`, `smallImage` | `string` | Image keys uploaded to this Discord application. Use 1–128 ASCII letters, digits, hyphens or underscores. Keys are lowercased. |
| `largeText`, `smallText` | `string` | Tooltip for the corresponding image key, with the same limits as details. |
| `startTimestamp`, `endTimestamp` | `number` | Absolute Unix time in milliseconds, converted to whole seconds for RPC. The end must follow the start. |
| `buttons` | `readonly DiscordButton[]` | Up to two public links in display order. Each has a printable `label` of 1–32 characters and an absolute HTTP(S) `url` of up to 512 characters without credentials. |

Each update replaces the full activity. Include the buttons on each update that should show them. Omit the field or pass an empty list to remove the links. Anyone who can see the activity may see the links, so leave private invite tokens and draft access keys out of URLs. The [Discord activity button format](https://docs.discord.com/developers/events/gateway-events#activity-object-activity-buttons) uses label and URL objects.

Publish on changes. A background worker combines updates, sends at most one new activity every four seconds and restores the latest value on reconnect. Clearing bypasses the update delay. Scripts cannot choose the IPC endpoint, application ID, process ID or arbitrary RPC commands. The synchronous host operation `discord` accepts `available`, `connected`, `set` (with `activity`) and `clear` actions.
