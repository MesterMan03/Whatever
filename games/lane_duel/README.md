# Lane Duel

The client packs the source sprites into a shared page at startup. Edit a PNG under [assets](mods/core/assets) and restart. The server skips this work.

Two ships face each other across five lanes. Move into the opponent’s lane and fire to score a point. Both ships can dodge. The server assigns seats, limits movement and firing rates, resolves hits, and sends the same beam and score to both clients. A new pairing starts at 0–0.

| Action | Keyboard | Xbox |
|---|---|---|
| Move one lane | A / D or left / right arrow | D-pad left / right |
| Fire or retry a connection | Space | RT or A |

## Play on a LAN

From the repository root, start the server and a desktop client in separate terminals.

```sh
cargo run --release -p Whatever -- --mode server --project games/lane_duel
cargo run --release -p Whatever -- --mode client --project games/lane_duel
```

The server listens on UDP 4477. The desktop client joins loopback by default. On another machine, open F2 and enter `duel join <server-ip>:4477`. This development game uses QUIC with trust on first use and remembers the server identity.

For a controller-only Xbox, set `defaultServer` in [settings.ts](mods/core/scripts/settings.ts) to the PC’s LAN address before exporting. Both clients must be able to reach the same server. If the host firewall filters inbound traffic, allow the server executable’s UDP port from the console.

```sh
wmod package games/lane_duel --target xbox --output builds/lane-duel-xbox
```

Create the parent output folder first. Install the exported layout using the [Xbox deployment instructions](../../docs/XBOX_UWP.md).
