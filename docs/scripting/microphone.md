# `Microphone`

Desktop mods that use a microphone declare the permission in their own `mod.toml`.

```toml
[permissions]
microphone = true
```

Before any mod code runs, the desktop player asks separately for each requesting
client script. The host records Allow and Deny outside script storage, under
`Whatever/.permissions/<game-id>/<mod-id>.microphone.json` in the user's local
data directory. Delete that file with the game closed to reconsider a decision.
A changed SHA-256 prompts again. The checksum covers the entry point, mod ID,
sorted mod paths and bytes (including metadata), and the executable modules
after SDK linking and script edits. Repacking identical content retains consent.
An unavailable prompt or unreadable mod fails closed. Servers and Xbox have no
access. Operating system privacy controls still apply.

`Microphone.granted` reports the engine decision. Other calls throw when access
is denied. The native host identifies the calling VM. This API never opens a
device at startup. Call `Microphone.devices()` for an array of input names.
Use `Microphone.start(name)` to select an input or `Microphone.start()` for the
system default. Only one owner can record at a time. Show a recording indicator
and provide a stop control. Handle device errors and focus loss in the mod.

`Microphone.read()` drains the input. `Microphone.stop()` drains it and releases
the device. Both return a `MicrophoneChunk` with `sampleRate` (Hz) and
`pcm16Base64` (base64 of signed, mono, little-endian 16-bit samples). Empty
blocks are valid. Poll at least once per second. The host drops the stream
after two seconds without a read, on focus loss, suspension, owner exit or
shutdown. A new recording requires another start call. The API uses the
synchronous native `microphone` operation with actions `granted`, `devices`,
`start`, `read` and `stop`. The engine never persists or broadcasts the samples.
