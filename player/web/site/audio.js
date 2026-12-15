// Decode once per distinct asset before the first script turn. Offline
// decoding needs no autoplay permission. Playback starts on a user gesture.
export function createAudio() {
  const buffers = new Map();
  const handles = new Map();
  const pending = [];
  let decoder;
  let context;

  function decodeAudio(key, bytes) {
    if (buffers.has(key)) return;
    buffers.set(key, null);
    if (!window.OfflineAudioContext) return;
    decoder ??= new OfflineAudioContext(2, 1, 48000);
    // wasm-bindgen lends a temporary view. Never retain it across a promise.
    pending.push(decoder.decodeAudioData(bytes.slice().buffer)
      .then(buffer => buffers.set(key, buffer))
      .catch(error => console.warn("Could not decode audio", error)));
  }

  function position(h) {
    const elapsed = h.source ? (context.currentTime - h.started) * h.speed : 0;
    const time = Math.max(0, h.offset + elapsed);
    return h.loop ? time % h.buffer.duration : Math.min(time, h.buffer.duration);
  }
  function pause(h) {
    h.offset = position(h);
    if (h.source) {
      h.source.onended = null;
      h.source.stop();
      h.source.disconnect();
      h.source = null;
    }
  }
  function start(h) {
    pause(h);
    if (h.offset >= h.buffer.duration) h.offset = 0;
    const source = context.createBufferSource();
    source.buffer = h.buffer;
    source.playbackRate.value = h.speed;
    source.loop = h.loop;
    source.connect(h.gain);
    h.finished = false;
    h.source = source;
    source.onended = () => {
      if (h.source !== source) return;
      h.offset = h.buffer.duration;
      h.source = null;
      h.finished = true;
      source.disconnect();
    };
    h.started = context.currentTime;
    source.start(0, h.offset);
  }
  function close(id) {
    const h = handles.get(id);
    if (h) {
      pause(h);
      h.gain.disconnect();
      handles.delete(id);
    }
  }
  function operation(op, id, args) {
    if (op === "poll") {
      const finished = [];
      for (const [key, h] of handles) {
        if (h.auto && h.finished) {
          close(key);
          finished.push([h.owner, key]);
        }
      }
      return finished;
    }
    if (op === "stop") {
      close(id);
      return null;
    }
    if (op === "load") {
      const [owner, key, opts] = args;
      const buffer = buffers.get(key);
      if (window.AudioContext && buffer) context ??= new AudioContext();
      if (!context || !buffer) throw Error("Audio is unavailable or the format is unsupported");
      close(id);
      const gain = context.createGain();
      gain.gain.value = opts.volume;
      gain.connect(context.destination);
      const handle = {
        owner, buffer, gain, source: null, offset: opts.seek_ms / 1000, speed: opts.speed,
        loop: opts.loop_, auto: opts.close_strategy === "Auto", finished: false,
      };
      handles.set(id, handle);
      if (opts.play) start(handle);
      return { duration_ms: Math.round(buffer.duration * 1000), sample_rate: buffer.sampleRate, channels: buffer.numberOfChannels };
    }
    const h = handles.get(id);
    if (!h) throw Error("Unknown audio handle");
    const previous = Math.floor(position(h) * 1000);
    switch (op) {
      case "play":
        h.gain.gain.value = args[0] ?? h.gain.gain.value;
        if (args[1] != null && args[1] !== h.speed) {
          h.offset = position(h);
          h.started = context.currentTime;
          h.speed = args[1];
          if (h.source) h.source.playbackRate.value = h.speed;
        }
        // Scripts also use play() to change the volume of a looping source.
        if (!h.source) start(h);
        break;
      case "pause":
        pause(h);
        break;
      case "seek":
      case "seekTo": {
        const playing = !!h.source;
        pause(h);
        const ms = op === "seek" ? previous + args : args;
        h.offset = Math.max(0, Math.min(ms / 1000, h.buffer.duration));
        h.finished = false;
        if (playing && h.offset < h.buffer.duration) start(h);
        if (op === "seekTo") return previous;
        break;
      }
      case "loop":
        h.offset = position(h);
        h.started = context.currentTime;
        h.loop = args;
        if (h.source) h.source.loop = args;
        return null;
      case "query":
        return { position_ms: previous, volume: h.gain.gain.value, speed: h.speed, is_playing: !!h.source, is_looping: h.loop };
      default:
        throw Error("Unexpected audio operation");
    }
    return Math.floor(position(h) * 1000);
  }
  return {
    decodeAudio,
    audio: (op, id, data) => JSON.stringify(operation(op, id, JSON.parse(data))),
    ready: () => Promise.all(pending),
    unlock() {
      if (!window.AudioContext) return;
      context ??= new AudioContext();
      if (context.state === "suspended") context.resume().catch(console.warn);
    },
    suspend(hidden) {
      if (!context) return;
      (hidden ? context.suspend() : context.resume()).catch(console.warn);
    },
    close() {
      for (const id of handles.keys()) close(id);
      context?.close().catch(console.warn);
    },
  };
}
