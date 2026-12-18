// The only executable module a game gets is the engine-owned QuickJS guest.
// Each instance has its own memory, budget, module graph and pending reply.
const encoder = new TextEncoder();
const decoder = new TextDecoder("utf-8", { fatal: true });
const maxBuffer = 64 * 1024 * 1024;
const empty = new Uint8Array();

export function guestFactory(module, host) {
  return () => {
    let guest;
    let reply;
    let remaining = 0;
    let deadline = Infinity;
    const start = performance.now();

    function bytes(pointer, length, limit = maxBuffer) {
      if (pointer < 0 || length < 0 || length > limit) throw Error("Invalid guest buffer");
      return new Uint8Array(guest.memory.buffer, pointer, length);
    }
    const text = (p, n) => decoder.decode(bytes(p, n, 1024));
    function charge(cost) {
      remaining -= Math.max(1, Math.floor(cost));
      if (remaining < 0) throw Error("Script host call budget exhausted");
    }
    function respond(data, sign = 1) {
      if (data.length > maxBuffer) throw Error("Engine response exceeds limit");
      reply = data;
      return sign * data.length;
    }
    function typed(run, cost = 1) {
      charge(cost);
      try {
        return respond(run());
      } catch (error) {
        return respond(encoder.encode("Engine operation failed: " + error.message), -1);
      }
    }

    const whatever = {
      expired: () => Number(performance.now() >= deadline),
      request(p, n) {
        charge(1);
        return respond(host.webHostJson(bytes(p, n), performance.now() - start, guest.memory.buffer.byteLength));
      },
      response(p, n) {
        if (reply?.length !== n) throw Error("Invalid reply buffer");
        bytes(p, n).set(reply);
        reply = undefined;
        return n;
      },
      pose: (p, n, field, x, y, z, w) =>
        typed(() => host.webHostPose(text(p, n), false, field, x, y, z, w)),
      read_pose: (p, n, world) =>
        typed(() => host.webHostPose(text(p, n), true, world, 0, 0, 0, 0)),
      scalar: (p, n, k, l, instance, field, value) =>
        typed(() => host.webHostScalar(text(p, n), text(k, l), instance, field, value)),
      component_sync: (p, n) => typed(() => host.webHostData(0, bytes(p, n), empty)),
      read_columns: (p, n) => typed(() => host.webHostData(1, bytes(p, n, 65536), empty)),
      commit_columns: (p, n, v, length) =>
        typed(() => host.webHostData(2, bytes(p, n, 65536), bytes(v, length, 800000)), length / 8),
      move_many: (p, n) =>
        typed(() => host.webHostData(3, empty, bytes(p, n, 65536 * 20)), n / 20),
      graphics_write: (p, n, v, length) =>
        typed(() => host.webHostData(4, bytes(p, n, 1024), bytes(v, length, 32 << 20)), 1 + Math.floor(length / 1024)),
    };
    guest = new WebAssembly.Instance(module, {
      whatever,
      env: { __rquickjs_host_now_us: () => Date.now() * 1000 },
    }).exports;
    const result = () => decoder.decode(bytes(guest.result_pointer(), guest.result_length()));
    if (guest.initialize()) throw Error(result());

    return (command, source, budget) => {
      if (command !== "load_package" && command !== "evaluate") throw Error("Unknown VM command");
      remaining = budget;
      deadline = performance.now() + (command === "load_package" ? 10000 : 4000);
      const data = encoder.encode(source);
      if (data.length > maxBuffer) throw Error("Script input exceeds limit");
      const p = guest.allocate(data.length);
      try {
        bytes(p, data.length).set(data);
        if (guest[command](p, data.length) || guest.drain_jobs()) throw Error(result());
        return result();
      } finally {
        remaining = 0;
        reply = undefined;
        guest.deallocate(p, data.length);
      }
    };
  };
}
