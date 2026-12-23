# Steam proximity voice

`Voice` belongs to the desktop client mod that owns a [Steam connection or listener](network.md#steam-lobbies-and-p2p). The core mod can delegate this via `steam_network`. QUIC, LAN, web and dedicated servers have no Steam voice session. Use the same engine version on both ends. Steam lobby protocol 2 reserves datagram ID 65535.

## Consent

Call `Voice.requestMicrophone(): void` from a pointer or controller press in a focused game. A native prompt asks permission for this lobby. Approval lets the mod control Steam voice transmission while focused. It does not grant access to raw microphone samples. The prompt runs asynchronously. Keep updating the scene while it is open. Denial allows listening. Capture stops on focus loss, suspension, session teardown or a missed update timeout of 300 ms.

## Updating the scene

Call `Voice.update(scene: Voice.Scene): Voice.Status` once per simulation tick, including on a muted host. Both methods are synchronous native calls using `steam_voice` with action `request` or `update`. They throw outside an owned Steam session. Audio stays native.

```ts
import { Voice } from "@whatever-engine/api";

function hostVoice(guestPeer: string, talking: boolean) {
  return Voice.update({
    local: 1,
    seats: [
      { seat: 1, position: [0, 1.6, 0], volume: 1, muffled: false },
      { seat: 2, peer: guestPeer, position: [3, 1.6, 0], volume: 1, muffled: false },
    ],
    right: [1, 0, 0],
    near: 2, range: 15, maxRange: 35, volume: 1,
    transmit: talking, monitor: false,
  });
}
```

- `local` is the local seat number. `seats` contains up to 16 unique `Voice.Seat` entries numbered 1–255. Omit an unassigned listener to keep relaying without listening or transmitting. Guests use the same seat numbers and omit `peer`.
- On the host, set `peer` to the authenticated `Network.Client.id` of each admitted guest. The host derives seat and Steam identity from the connection, ignores claimed identities and forwards compressed audio only inside the speaker's range. The lobby host receives guest audio even outside hearing range. Choose a trusted host.
- `position` and `right` are 3D vectors in world space. Use head positions and the camera's right direction. Set `muffled` for local low-pass filtering and attenuation through obstacles.
- Distances are in metres. Gain fades from `near` to the sender's `range`. The host caps ranges with `maxRange`. Require 0 ≤ near < range ≤ maxRange ≤ 650, with range at least 0.01. Master and per-seat `volume` are local multipliers from 0 to 2. Zero mutes playback. Steam blocked and ignored senders are filtered.
- Set `transmit` only while the player's input mode allows it. `monitor` overrides transmission for a local loopback test. Use headphones.
- `Voice.Status` reports boolean `available`, `pending`, `failed` (capture error), `transmitting` and `monitoring`. `granted` is null until a decision, then boolean. `levels` maps active seat numbers to approximate speech amplitudes from 0 to 1. Missing entries are silent.

Voice uses unreliable, sequenced datagrams. Incomplete frames expire. Each speaker has an independent bounded playback buffer with 60 ms of initial silence. Packet loss can cause audible gaps.
