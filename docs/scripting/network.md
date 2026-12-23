# `Network`

Prefer the shared `Type`, `Struct` and `Infer` exports. The `Network` aliases remain supported. Unsupported nested types are checked for packets and client data. After a client-data write fails, `flushData()` continues to report that failure for that client.

The engine owns QUIC and Steam transports, TLS, schema validation and binary codecs. Registration validates a specification without opening sockets. Choose a transport when starting the endpoint. Mod code uses the bundled API broker and receives no raw sockets or direct network globals.

```ts
// protocol.ts
import { Network, Type, type Infer } from "@whatever-engine/api";

const Hello = Network.Packet({name: Type.String.with({maxLength: 64})});
export const Game = Network.Specification("my_mod:game", {
  login: {
    serverbound: {hello: Hello},
    clientbound: {welcome: Network.Packet({playerId: Type.I32})},
  },
});
type HelloData = Infer<typeof Hello>;
```

The client entry registers that specification.

```ts
import { Game } from "./protocol.ts";
import { Network } from "@whatever-engine/api";

const client = await Network.registerClient(Game);
const bytes = await client.encodePacket("login.hello", {name: "Alex"});
const decoded = await client.decodePacket(bytes); // discriminated union: packet, direction, state, data
```

Definitions are immutable snapshots. Structs and packets use ordered, named fields; arrays accept any descriptor, including structs and optional values. States/packet names are ASCII identifiers, without dots; unsafe property names are rejected. A specification ID must use the registering mod's namespace. Define shared schemas in a local module imported by both side entries, as in `games/test/mods/network_example/scripts/network.ts`.

| Descriptor | JavaScript value | Wire representation |
|---|---|---|
| `Type.I32` | integer number, signed 32-bit | Four bytes, big endian |
| `Type.F64` | finite number | Eight IEEE-754 bytes, big endian |
| `Type.VarInt` | integer number, signed 32-bit | ZigZag followed by ULEB128 |
| `Type.Bool` | boolean | One byte; decoding treats nonzero as true |
| `Type.String` | string | Unsigned ULEB128 UTF-8 byte length, then UTF-8 |
| `Type.Array(type, {maxLength?})` | array | Unsigned ULEB128 element count, then elements |
| `Type.Optional(type)` | value or undefined | Presence byte, then value when present |
| `Struct(fields)` | object | Field values in declared order |

Optional object fields can be omitted. Undefined is represented as null only inside private JSON IPC; it is restored to undefined by the SDK. Public values do not accept null as a substitute. Nested optionals, sparse arrays, unknown object fields, out-of-range numbers and malformed UTF-8 are rejected. Numeric `.with({min?, max?})` bounds affect validation and specification metadata, with no extra wire bytes. String `.with({maxLength})` bounds count UTF-8 bytes.

Native limits: 1 MiB per encoded packet including its two-byte ID, up to 65,536 array elements, 32 schema nesting levels, 100,000 schema/value nodes and 1,024 states. A protocol may contain 65,536 packets. IDs increment across states and both directions, in state declaration order, serverbound then clientbound within each state. Mod load order has no effect. States group packets as metadata; no connection state machine is imposed.

Registration checks the runtime side, ownership, names, schema constraints and server defaults before returning an engine handle. Conflicting/repeated registrations fail; `close()` releases the registration, and mod process exit removes its registrations. The fingerprint is SHA-256 of the ordered canonical specification; native conflict checks also compare the full manifest, and QUIC negotiation checks the digest before delivering mod events.

Both registration handles expose `id`, `specificationId`, `fingerprint`, readonly `packets` (ID/path/state/direction), `decodePacket(bytes)` and `close()`. Client `encodePacket/send/on` and server equivalents infer names/payloads from direction. A client sends serverbound and receives clientbound packets; a server does the reverse. `decodePacket` is an offline inspection method for either direction and does not dispatch receive handlers. Its bytes contain `[u16 packet ID][payload]`, independent of stream framing. The fingerprint is SHA-256 of the ordered canonical specification; client-data definitions are excluded.

The server entry imports the same `Game` specification and declares per-client data.

```ts
import { Game } from "./protocol.ts";
import { Network, Struct, Type } from "@whatever-engine/api";

const ClientData = Struct({
  playerId: Type.Optional(Type.I32),
  tags: Type.Array(Type.String),
});
const server = await Network.registerServer(Game, {
  clientData: ClientData,
  initialClientData: {tags: []},
});
server.on("login.hello", async (packet, client) => {
  client.data.playerId = 42;
  client.data.tags.push(packet.name);
  await client.flushData();
  await server.send(client, "login.welcome", {playerId: client.data.playerId});
});
```

Required client-data fields need initial values. Native connection allocation copies defaults independently for each peer; data remains server/mod-local and is excluded from the wire fingerprint. The SDK proxy validates assignments, nested edits and array mutations before submitting ordered snapshots to native storage. `flushData()` awaits outstanding writes and reports rejected updates. Disconnect makes the data view read-only for cleanup; reconnect gets fresh defaults. `server.validateClientData(value)` validates and copies data offline without inventing a connected peer.

`on(packet, handler)` returns unsubscribe; client handlers receive data, server handlers receive data and `Network.Client<D>`. `server.onConnect/onDisconnect` likewise return unsubscribe. `server.clients` and `getClient(id)` return typed handles. Server `send(client, packet, data)` requires a client belonging to that registration. `broadcast(packet, data)` is explicit. Callback failures and asynchronous data-update failures are logged. Server handlers additionally receive a `Network.PacketContext` as their third argument; client packet handlers receive it as their second argument. Its `transport` is `"stream"` or `"datagram"`.

## Listen servers in a desktop client

A player can host a session without starting a separate headless process. In the game's core `mod.toml`, list the mod IDs allowed to register a client-side listener. Declarations on other manifests have no effect.

```toml
[permissions]
listen_servers = ["my_mod"]
```

In that mod's client entry use `Network.registerHost` with the same specification and client data as a dedicated server. The game decides when the player starts hosting. Registration alone opens no socket. Bind to loopback for same-machine play. Make binding LAN interfaces an explicit choice.

```ts
const host = await Network.registerHost(Game, {
  clientData: ClientData,
  initialClientData: {tags: []},
});
host.on("login.hello", async (packet, client) => {
  await host.send(client, "login.welcome", {playerId: 1});
});
await host.listen({address: "127.0.0.1:4444", maxClients: 3});
```

`Engine.mode` remains `"client"`. The endpoint has the full server API, including per-peer ownership, connection callbacks, send, broadcast, stop and close. A second client joins using the existing `registerClient` and `connect` calls. Close the host registration before changing roles on the same specification. `registerServer` still requires server mode. Receiving a connection does not grant game privileges. Validate the player and their actions in the hosting script.

## Steam lobbies and P2P

Use [Steam Networking Sockets](https://partner.steamgames.com/doc/api/ISteamNetworkingSockets) to host a desktop game that friends can join without entering an IP address. This is a player-hosted session. The host runs game logic, holds the lobby and decides which players can enter. QUIC endpoints remain available even with Steam offline.

Steam lobby protocol 2 supports [proximity voice](voice.md). The owning mod may submit an admitted speaker list each tick. The Steam transport reserves packet ID 65535 for unreliable voice fragments.

Configure your game's App ID in the [Steam build settings](../EXPORTS.md#steamworks-and-game-center). For a local [Spacewar test](https://partner.steamgames.com/doc/sdk/api/example), use App ID 480 and start Steam before the game. Keep development `steam_appid.txt` out of a production depot. Only the optional Steam build needs the SDK redistributable. Steam features are unavailable for a server process.

The core manifest grants access to the trusted game's lobby code. Steam access and permission to host a listen server are separate. A guest needs only the Steam grant. Core can use the Steam API directly and needs its own listen grant to register a host.

```toml
[permissions]
listen_servers = ["my_mod"]
steam_network = ["my_mod"]
```

Register the host as in the previous example. Use the same specification, event handlers, client data and send functions. Choose one listener for this registration.

```ts
const status = await Network.steamStatus();
if (status.online) {
  const lobby = await host.listenSteam({visibility: "private", maxClients: 3});
  host.onStopped(reason => showError(reason));
  if (status.overlay) inviteButton.onPress(() => host.inviteSteam());
}
```

- `Network.steamStatus()` returns `available`, `online`, `overlay` and `invitation`. A missing provider reports false for all three flags. An invitation is null or `{lobbyId, accepted}`. An accepted Steam join request supersedes a passive invitation. A `+connect_lobby <lobbyId>` launch argument also opens a pending invitation. Steam starts the app registered to that App ID, so open both test builds before accepting an invitation when using Spacewar. Ask the player before changing scenes or sending character data. `Network.dismissSteamInvite(lobbyId)` clears only the matching request.
- `listenSteam(options?)` resolves after the listener opens and metadata is published. `visibility` defaults to `"private"`, where an invitation is required. With `"friends"`, friends can also enter by ID. Neither mode publishes a public lobby. [Valve's lobby types](https://partner.steamgames.com/doc/api/ISteamMatchmaking#ELobbyType) determine who can enter. Use `maxClients` from 1 to 249 guest slots (default 128), and a virtual port from 0 to 999 (default 0). The listener result contains `address`, `lobbyId`, `transport: "steam"` and `visibility`.
- `host.inviteSteam()` opens the [Steam invite picker](https://partner.steamgames.com/doc/api/ISteamFriends#ActivateGameOverlayInviteDialog) on an actual pointer or controller press. Call it in that tick without awaiting anything first. The overlay may be unavailable on direct development launches. Support a friends-only session and let the joining player enter its lobby ID.
- `client.connectSteam({lobbyId})` uses the Steam lobby ID, distinct from the host's Steam ID. Keep both as decimal strings throughout. The client joins only on this explicit call. The game ID, owner, protocol version and specification fingerprint must match. The host checks membership before accepting. A matching reliable handshake binds the socket to the lobby and schema. Read `connection.steamId` for the authenticated remote identity and `connection.lobbyId` for the session. Server-side client handles expose `client.connection` too.
- Reliable packets retain the 1 MiB typed packet limit. They use ordered fragments up to 64 KiB with bounded decompression and backpressure. Datagram delivery is unordered and unreliable, with a 1,000-byte limit including the packet ID. Always check `maxDatagramSize`.
- A game can have one Steam lobby endpoint at a time. Stop or close the host, or disconnect the guest, to leave. Closing the registration releases the specification. Loss of lobby ownership or prolonged logout ends the session. `host.onStopped` signals an unexpected listener loss. There is no host migration. Closing during setup rejects the pending operation and releases late lobby results.
- The engine validates the wire protocol. Games still need to check content compatibility, ownership and actions. Never use received script text as code.

To run the optional live smoke checks, build the platform test `steam_network` or the engine library test executable with Cargo's `--no-run`, stage the corresponding desktop dependencies and Steam redistributable beside it, and run from that directory with a development App ID of 480. Use `--ignored private_lobby_and_p2p` or `--ignored private_spacewar_registry_roundtrip` respectively. These private single-account checks exercise Steam's real API and loopback sockets. Test an internet path separately with two accounts.

## QUIC connections and delivery

Install handlers before starting transport:

```typescript
// Server entry; both sides have already registered the shared Game specification.
server.onConnect(async client => {
  // Defaults are independent per connection. These callbacks gate incoming packets.
  client.data.playerId = nextPlayerId++;
  await client.flushData();
});
const listener = await server.listen({address: "0.0.0.0:4444", maxClients: 128});

// Client entry. Strict certificate validation is the API default.
// This local development example explicitly enables TOFU fallback:
await client.connect({address: "localhost:4444", trust: "tofu"});
await client.send("login.hello", {name: "Alex"});
```

`listen` requires a numeric IP and port; port zero chooses a free port. It returns `Network.ListenerInfo {address}`; `server.listener` and `server.listening` expose listener state. `maxClients` defaults to 128 and accepts 1–65536, counting pending TLS handshakes as well as connected clients. `server.stop()` stops the listener and disconnects peers while preserving registration. `server.disconnect(client, reason?)` disconnects one owned client.

Calling `listen` again after `stop` waits for the previous listener's tasks and UDP socket to retire before binding, so reopening the same port needs no caller-side delay or retry.

`connect` accepts `host:port` or `[IPv6]:port`, resolves DNS in native code, and completes after TLS and specification negotiation. It returns `Network.ConnectionInfo {address, maxDatagramSize}`; the datagram limit is the initial negotiated limit and is checked again against the current limit on every send. `client.connected` and `client.connection` expose state. `client.disconnect()` permits reconnecting the same registration. Both sides provide `onConnect` and `onDisconnect` subscriptions; the client connect callback receives connection info, the client disconnect callback a reason, and the server disconnect callback receives the peer and reason. Reconnection creates fresh native peer handles/defaults. Old handles fail sends and writes.

`send` and `broadcast` accept optional `Network.SendOptions {transport?: "stream" | "datagram"}`. The default is one reliable, ordered application stream per connection; independent application streams are not yet exposed. Stream frames are `[unsigned ULEB128 length][u16 big-endian packet ID][payload]`, where length counts ID and payload and excludes its own prefix. Datagram frames are just `[u16 packet ID][payload]`. Datagrams are unordered, may be lost, and must fit the current QUIC limit; oversized datagrams fail without automatic fragmentation or fallback. Reliable frames are capped at 1 MiB including the ID. Strings/arrays use unsigned ULEB128 lengths; standalone VarInt remains ZigZag + ULEB128.

Each connection binds one specification. A reserved control stream exchanges `WHATEVER/1\0` plus its 32-byte SHA-256 digest before mod events are emitted. The server opens one application stream with a one-time one-byte kind marker with value `0`; subsequent bytes are the frames above. Protocol states remain metadata, with IDs unique across every state and direction within the specification. Unknown IDs, wrong directions, invalid payloads, noncanonical/oversized framing, and schema mismatches terminate the connection.

Successful sends mean validation and acceptance into a bounded local queue; they do not acknowledge remote application delivery. Each peer has 64 outgoing packet slots and a 4 MiB byte budget. Broadcast reserves capacity for every current peer before enqueueing, or fails without partial enqueue. The service uses bounded command/event queues. Connect callbacks finish before incoming packets are dispatched, and packet callbacks are acknowledged/serialized per peer; other peers continue independently. Awaiting a reply to an incoming packet inside its own handler would hold that peer's receive queue: send the request and return, then handle the reply separately. Callback errors are logged; failed connect callbacks close the peer. Disconnect/close is immediate and does not flush queued messages. Closing registrations, stopping the engine or reaping a mod closes its network resources.

## Certificates and TOFU

`trust: "strict"` validates the certificate chain, validity and server name against native OS roots. `trust: "tofu"` first attempts the same validation. If this is a new untrusted server, it accepts and remembers the server's SHA-256 public-key identity after TLS proves key possession and the specification handshake succeeds. Future connections must match that key. Servers previously CA-validated while using TOFU policy continue requiring valid CA authentication; they never silently downgrade to TOFU. Certificate renewal with the same pinned key works. The first TOFU connection has no independent protection against server impersonation.

The native engine stores server identities and trust records under the OS local-data directory `WhateverNetwork/<game_id>`, outside every mod's broker-accessible directory. Mods cannot choose certificate/key paths or rewrite the trust database. Development servers generate a persistent self-signed identity automatically. Operators can provide `--tls-cert <chain.pem> --tls-key <key.pem>` and optional client `--tls-ca <authority.pem>`. `--network-data <directory>` selects a separate native identity/trust directory. Trust entries are scoped to the normalized server host and port, independent of specification changes. An unexpected key change fails the connection; explicit trust-management UI is a later addition. No certificate fingerprint is required in the ordinary client API or commands.
