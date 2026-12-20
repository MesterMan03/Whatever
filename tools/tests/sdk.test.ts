import { expect, test } from "bun:test";
import ts from "typescript";
import { hostComponent, hostOptions, scriptComponent, scriptFields, scriptOptions } from "../../runtime/src/host-fields.ts";
import { liveValue } from "../../runtime/src/live.ts";

test("idle profiler regions preserve results and exceptions without a VM", async () => {
  const { Profiler } = await import("../../runtime/dist/index.js");
  expect(Profiler.recording).toBe(false);
  let count = 0;
  expect(Profiler.measure("prepare", () => ++count)).toBe(1);
  expect(() => Profiler.measure("throw", () => { throw new Error("propagated"); })).toThrow("propagated");
});

test("SDK field conversion preserves identifiers, record keys and native camelCase options", () => {
  const dependencies = { game_tools: "^1" };
  const manifest = scriptFields({ load_order: { after: ["game_tools"] }, dependencies });
  expect(manifest.loadOrder.after).toEqual(["game_tools"]);
  expect(manifest.dependencies).toBe(dependencies);
  const fields = [{ name: "player_name", schema: { kind: "string", maxLength: 32 } }];
  const nativeFields = hostOptions(fields);
  expect(nativeFields).toEqual([{ name: "player_name", schema: { kind: "string", max_length: 32 } }]);
  expect(scriptOptions(nativeFields)).toEqual(fields);
  const motors = { angularX: { targetVelocity: 1, maxForce: 2 } };
  const joint = { connectedBody: { $entity: "4:1" }, rapier: { coupledAxes: ["angularX"], motors } };
  const nativeJoint = hostComponent("core:joint", joint);
  expect(nativeJoint).toEqual({
    connectedBody: joint.connectedBody, rapier: { coupled_axes: ["angularX"], motors },
  });
  expect(scriptComponent("core:joint", nativeJoint)).toEqual(joint);
  const custom = { font_size: 16, rapier: { key_name: "value" } };
  expect(scriptComponent("game_tools:custom", custom)).toBe(custom);
  expect(hostComponent("game_tools:custom", custom)).toBe(custom);
});

test("native presentation components preserve their scene field names and own their defaults", async () => {
  const { BuiltInComponents: C, Scene } = await import("../../runtime/dist/index.js");
  const panel = new C.ScreenPanel({ surfaceScale: 2, text: "One", fontSize: 16, borderWidth: 3, order: 2.8 });
  panel.anchor[0] = 1;
  expect(new C.ScreenPanel().anchor).toEqual([0, 0]);
  expect(new C.ScreenPanel().surfaceScale).toBe(0);
  expect(panel.id).toBe("core:screen_panel");
  expect(panel.order).toBe(2);
  expect(hostComponent(panel.id, panel)).toMatchObject({ fontSize: 16, borderWidth: 3, surfaceScale: 2 });
  expect(typeof Scene.addScreenPanel).toBe("function");
  const icon = new C.ScreenPanel({ cornerRadius: 7, paths: [[[0, 0], [1, 1]]], strokeWidth: 2 });
  expect(hostComponent(icon.id, icon)).toMatchObject({ cornerRadius: 7, paths: icon.paths, strokeWidth: 2 });
  const shape = new C.MeshRenderer({
    shader: "demo://mesh.wgsl",
    geometry: { vertices: [[0, 0, 0, 0, 0, 0, 1, 0], [0, 0, 1, 0, 1, 0, 1, 0], [1, 0, 0, 1, 0, 0, 1, 0]], indices: [0, 1, 2], doubleSided: true },
  });
  expect(hostComponent(shape.id, shape)).toMatchObject({ geometry: shape.geometry });
  const beam = new C.SpotLight({ outerDegrees: 34, mode: "mixed", shadows: true });
  expect(hostComponent(beam.id, beam)).toMatchObject({ outerDegrees: 34, mode: "mixed", shadows: true });
  expect(new C.PointLight().shadows).toBe(false);
  const caster = new C.MeshRenderer({ mesh: "a://door.glb", shader: "a://s.wgsl", castShadows: true });
  expect(hostComponent(caster.id, caster)).toMatchObject({ castShadows: true, bakeOccluder: false });
  expect(new C.LightVolume().gain).toBe(1);
  expect(hostComponent("core:camera", { postShader: "a://s.wgsl" }))
    .toEqual({ post_shader: "a://s.wgsl" });
});

test("camera outputs and per-view renderers round-trip through native components", async () => {
  const { BuiltInComponents: C } = await import("../../runtime/dist/index.js");
  expect(new C.Camera().target).toBeNull();
  expect(new C.Camera().reflections).toBeNull();
  expect(new C.Camera().volumetrics).toBe("off");
  expect(new C.PointLight().scattering).toBe(0);
  expect(hostComponent("core:spot_light", new C.SpotLight({ scattering: 0.02 }))).toMatchObject({ scattering: 0.02 });
  const camera = new C.Camera({
    volumetrics: "balanced",
    mist: [{ min: [0,-1,0], max: [10,2,10], color: [0.1,0.2,0.3], density: 0.03 }],
    target: { name: "west_hall", size: [384, 640], mirror: [1.2, 2] },
    reflections: { quality: "low", maxDistance: 1.8, maxTriangles: 20000, maxPasses: 1 },
  });
  const data = hostComponent(camera.id, camera);
  expect(scriptComponent(camera.id, data)).toMatchObject({ mist: camera.mist, volumetrics: "balanced" });
  expect(data.reflections).toEqual({ quality: "low", max_distance: 1.8, max_triangles: 20000, max_passes: 1 });
  expect(scriptComponent(camera.id, data).reflections).toEqual(camera.reflections);
  expect(scriptComponent(camera.id, data).target).toEqual(camera.target);
  const monitor = new C.SpriteRenderer({ shader: "a://screen.wgsl", cameraFeed: "west_hall" });
  expect(hostComponent(monitor.id, monitor)).toMatchObject({
    cameraFeed: "west_hall", visibility: "both",
  });
  const actor = new C.MeshRenderer({
    mesh: "a://person.glb", shader: "a://lit.wgsl", visibility: "camera",
  });
  expect(hostComponent(actor.id, actor)).toMatchObject({ visibility: "camera", cameraFeed: null });
});

test("nested live fields support reflection when the backing page is frozen", () => {
  let page: readonly { readonly value: number }[] = Object.freeze([Object.freeze({ value: 1 })]);
  const rows = liveValue(() => page, (value) => { page = value; });
  expect(Object.keys(rows)).toEqual(["0"]);
  expect(Object.keys(rows[0])).toEqual(["value"]);
  const row = Object.getOwnPropertyDescriptor(rows, "0")!.value;
  row.value = 2;
  expect(page[0].value).toBe(2);
});

test("the public source, declarations and executable SDK agree on value and type exports", async () => {
  const source = "runtime/src/index.ts";
  const types = "runtime/dist/index.d.ts";
  const program = ts.createProgram([source, types], {
    module: ts.ModuleKind.ESNext,
    moduleResolution: ts.ModuleResolutionKind.Bundler,
    target: ts.ScriptTarget.ESNext,
    allowImportingTsExtensions: true,
    noEmit: true,
    strict: true,
    types: [],
  });
  const checker = program.getTypeChecker();
  function surface(file: string) {
    const module = checker.getSymbolAtLocation(program.getSourceFile(file)!)!;
    return checker.getExportsOfModule(module).map((symbol) => {
      const target = symbol.flags & ts.SymbolFlags.Alias ? checker.getAliasedSymbol(symbol) : symbol;
      const typeOnly = symbol.declarations?.some((d) =>
        ts.isExportSpecifier(d) && (d.isTypeOnly || d.parent.parent.isTypeOnly)
      );
      return { name: symbol.name, value: !typeOnly && !!(target.flags & ts.SymbolFlags.Value) };
    }).sort((a, b) => a.name.localeCompare(b.name));
  }
  const expected = surface(source);
  expect(surface(types)).toEqual(expected);
  expect(expected.filter(({ name }) => name === "Pending" || name === "PendingEntity")).toEqual([]);
  const leakedNames = new Set<string>();
  function visit(node: ts.Node) {
    if (ts.isIdentifier(node) && /[a-z]_[a-z]/.test(node.text)) leakedNames.add(node.text);
    ts.forEachChild(node, visit);
  }
  visit(program.getSourceFile(types)!);
  expect([...leakedNames]).toEqual([]);
  const api = await import("../../runtime/dist/index.js");
  expect(Object.keys(api).sort()).toEqual(expected.filter((s) => s.value).map((s) => s.name).sort());
});

test("store-neutral calls pass keys unchanged and reject invalid scores before IPC", async () => {
  const host = globalThis as typeof globalThis & { __engineCall?: (payload: string) => string };
  const old = host.__engineCall;
  const messages: unknown[] = [];
  host.__engineCall = (payload) => {
    const message = JSON.parse(payload);
    messages.push(message);
    return JSON.stringify({ value: message.action === "status" ? "ready" : true });
  };
  try {
    const path = "../../runtime/dist/index.js?game-services";
    const { Achievements, GameServices, Leaderboards, Steam, GameCenter } =
      await import(path) as typeof import("../../runtime/dist/index.js");
    expect(GameServices.ready).toBe(true);
    expect(Achievements.unlock("first_win")).toBe(true);
    for (const invalid of [-2147483649, 2147483648, Infinity, NaN, 0.1])
      expect(Leaderboards.submit("time", invalid)).toBe(false);
    expect(Leaderboards.submit("time", -2147483648)).toBe(true);
    expect(Steam.openOverlay("community")).toBe(true);
    expect(GameCenter.setAccessPointVisible(false)).toBe(true);
    expect(messages).toEqual([
      { op: "game_services", action: "status" },
      { op: "game_services", action: "unlock", key: "first_win" },
      { op: "game_services", action: "submit", key: "time", score: -2147483648 },
      { op: "game_services", action: "overlay", panel: "community" },
      { op: "game_services", action: "accessPoint", visible: false },
    ]);
  } finally {
    if (old) host.__engineCall = old;
    else delete host.__engineCall;
  }
});

test("presentation reports the requested method and validates options before IPC", async () => {
  const host = globalThis as typeof globalThis & { __engineCall?: (payload: string) => string };
  const old = host.__engineCall;
  const messages: unknown[] = [];
  host.__engineCall = (payload) => {
    messages.push(JSON.parse(payload).message);
    return JSON.stringify({ value: [] });
  };
  try {
    const path = "../../runtime/dist/index.js?presentation";
    const { Window, RenderScale } = await import(path) as typeof import("../../runtime/dist/index.js");
    expect(RenderScale).toEqual({ Native: 1, UltraQuality: 0.77, Quality: 0.67, Balanced: 0.59, Performance: 0.5 });
    Window.setPresentation();
    for (const upscaler of ["nis", "fsr1", "fsr3", "metalFxSpatial", "metalFxTemporal", "bilinear"] as const) {
      Window.setPresentation({ upscaler, renderScale: RenderScale.Quality, sharpness: 0.7, frameGeneration: true });
    }
    for (const upscaler of ["vendor", null, 2, ["nis"]])
      expect(() => Window.setPresentation({ upscaler: upscaler as never })).toThrow("Unknown upscaler");
    expect(() => Window.setPresentation({ renderScale: 0.49 })).toThrow("renderScale");
    expect(() => Window.setPresentation({ sharpness: Number.NaN })).toThrow("sharpness");
    Window.resetPresentation();
    expect(messages).toEqual([
      { type: "SetPresentation", upscaler: "auto", render_scale: 1, sharpness: 0.35, frame_generation: false },
      ...["nis", "fsr1", "fsr3", "metalFxSpatial", "metalFxTemporal", "bilinear"].map((upscaler) => ({
        type: "SetPresentation", upscaler, render_scale: 0.67, sharpness: 0.7, frame_generation: true,
      })),
      { type: "ResetPresentation" },
    ]);
  } finally {
    if (old) host.__engineCall = old;
    else delete host.__engineCall;
  }
});

test("local quaternion writes skip transform reads and preserve other fields", async () => {
  const host = globalThis as typeof globalThis & {
    __writePose?: (...args: unknown[]) => string;
    __engineCall?: (payload: string) => string;
  };
  const write = host.__writePose;
  const native = host.__engineCall;
  const typed: unknown[][] = [];
  const messages: unknown[] = [];
  host.__writePose = (...args) => { typed.push(args); return ""; };
  host.__engineCall = (payload) => {
    messages.push(JSON.parse(payload).message);
    return JSON.stringify({ value: [] });
  };
  try {
    const path = "../../runtime/dist/index.js?quaternion";
    const { Entity } = await import(path) as typeof import("../../runtime/dist/index.js");
    const joint = new Entity("123:1");
    expect(joint.setRotation([0, 0.6, 0, 0.8])).toBe(joint);
    expect(joint.setEulerDegrees(0, 0, 0)).toBe(joint);
    expect(() => joint.setRotation([0, NaN, 0, 1])).toThrow("Non-finite transform");
    expect(typed).toEqual([["123:1", 2, 0, 0.6, 0, 0.8], ["123:1", 2, 0, 0, 0, 1]]);
    new Entity("spine").setRotation([0.6, 0, 0, 0.8]);
    expect(messages).toEqual([{
      type: "ComponentPatch", entity_id: "spine", component_type: "core:transform",
      data: { rotation: [0.6, 0, 0, 0.8] },
    }]);
  } finally {
    if (write) host.__writePose = write;
    else delete host.__writePose;
    if (native) host.__engineCall = native;
    else delete host.__engineCall;
  }
});

test("system text entry distinguishes edits, clears, cancellations and unavailable hosts", async () => {
  const host = globalThis as typeof globalThis & { __engineCall?: (payload: string) => string };
  const previous = host.__engineCall;
  const calls: unknown[] = [];
  const replies = ["Sára\n🎵", "", null, null];
  host.__engineCall = (payload) => {
    const message = JSON.parse(payload).message;
    const text = replies[calls.length];
    calls.push(message);
    return JSON.stringify({ value: [{
      type: "TextResponse", request_id: message.request_id, text,
      error: calls.length === 4 ? "System text entry unavailable" : null,
    }] });
  };
  try {
    const path = "../../runtime/dist/index.js?systemtext";
    const { Window } = await import(path) as typeof import("../../runtime/dist/index.js");
    await expect(Window.editText("🎵", 1)).rejects.toThrow(RangeError);
    await expect(Window.editText("", 16385)).rejects.toThrow(RangeError);
    await expect(Window.editText("", 0)).rejects.toThrow(RangeError);
    expect(await Window.editText("draft", 6000)).toBe("Sára\n🎵");
    expect(await Window.editText("clear")).toBe("");
    expect(await Window.editText("cancel")).toBeNull();
    await expect(Window.editText("fallback")).rejects.toThrow("unavailable");
    expect(calls).toHaveLength(4);
    expect(calls[0]).toMatchObject({ type: "EditText", text: "draft", max_length: 6000 });
  } finally {
    if (previous) host.__engineCall = previous;
    else delete host.__engineCall;
  }
});

test("audio forwards millisecond offsets and returns a single state snapshot per query", async () => {
  const commands: unknown[] = [];
  const host = globalThis as typeof globalThis & { __engineCall?: (payload: string) => string };
  const previous = host.__engineCall;
  host.__engineCall = (payload) => {
    const message = JSON.parse(payload).message;
    commands.push(message);
    const { request_id, audio_id } = message;
    if (message.type === "AudioLoad" && !message.play) {
      return JSON.stringify({ value: [{
        type: "AudioLoaded", request_id, audio_id, duration_ms: 3000, channels: 2, sample_rate: 48000,
      }] });
    }
    if (message.type === "AudioQuery") {
      return JSON.stringify({ value: [{
        type: "AudioState", request_id, audio_id, position_ms: 300, volume: 0.8, speed: 1,
        is_playing: false, is_looping: true,
      }] });
    }
    return JSON.stringify({ value: [] });
  };
  try {
    // The bundle captures its native connection at module initialization.
    const path = "../../runtime/dist/index.js?audio";
    const { Audio } = await import(path) as typeof import("../../runtime/dist/index.js");
    const tone = "core://tone.ogg";
    Audio.play({ path: tone, seekMs: 1500 });
    Audio.play({ path: tone, seek: 420 });
    expect(() => Audio.play({ path: tone, seekMs: -1 })).toThrow(RangeError);
    expect(commands).toEqual([
      expect.objectContaining({ type: "AudioLoad", path: tone, seek_ms: 1500 }),
      expect.objectContaining({ type: "AudioLoad", path: tone, seek_ms: 420 }),
    ]);
    const handle = await Audio.load({ path: tone, loop: true });
    expect(handle.info.durationMs).toBe(3000);
    expect(await handle.state()).toEqual({
      positionMs: 300, volume: 0.8, speed: 1, isPlaying: false, isLooping: true,
    });
    expect(commands).toHaveLength(4);
    let closed = 0;
    const off = handle.on("close", () => closed++);
    off();
    handle.on("close", () => closed++);
    handle.stop();
    handle.stop();
    expect(closed).toBe(1);
    await expect(handle.state()).rejects.toThrow("stopped");
  } finally {
    if (previous) host.__engineCall = previous;
    else delete host.__engineCall;
  }
});
