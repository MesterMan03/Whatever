import { text } from "node:stream/consumers";
import { spawnCaptured } from "../process.ts";
import { collectNativeLibraries } from "../native-libraries.ts";
import { nativeBinary } from "./native.ts";
import { afterAll, beforeAll, expect, test } from "bun:test";
import { copyFileSync, cpSync, existsSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { tmpdir } from "node:os";

const repository = resolve(import.meta.dirname, "../..");
const suffix = process.platform === "win32" ? ".exe" : "";
const built = nativeBinary("Whatever");
const jsc = process.env.WHATEVER_SCRIPT_VM === "jsc-trusted";
let directory: string;
let player: string;
beforeAll(() => {
  if (!existsSync(built)) throw Error("Run bun run build:native first");
  directory = mkdtempSync(join(tmpdir(), "whatever-portable-vm-"));
  player = join(directory, "Whatever" + suffix);
  copyFileSync(built, player);
  collectNativeLibraries(dirname(built), directory, [basename(built)]);
  if (jsc && process.platform === "win32") cpSync(join(dirname(built), "jsc"), join(directory, "jsc"), { recursive: true });
  // A leftover old host must never be launched, even when placed beside the player.
  writeFileSync(join(directory, "runtime" + suffix), "not an executable");
});
afterAll(() => rmSync(directory, { recursive: true, force: true }));

async function run(source: string, files: Record<string, string> = {}, expected = "PORTABLE_OK", observer?: string, gameVersion?: string, discordApplicationId?: string) {
  const project = mkdtempSync(join(directory, "game-"));
  const put = (name: string, value: string) => {
    const path = join(project, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, value);
  };
  put("mods/core/mod.toml", '[game]\nid="portable_vm"\ncompany="Portable Co"\n[mod]\nid="core"\nname="Portable"\nversion="' + (gameVersion ?? "1.0.0") + '"\n[script]\nentry="scripts/index.ts"\n');
  put("mods/core/scripts/index.ts", source);
  put("mods/observer/mod.toml", '[mod]\nid="observer"\nname="Observer"\nversion="1.0.0"\n[dependencies]\ncore="' + (gameVersion ? "=" + gameVersion : "*") + '"\n[script]\nentry="index.ts"\n');
  put("mods/observer/index.ts", observer ?? "import {Engine} from '@whatever-engine/api';let first=true;Engine.on('tick',()=>{if(first){first=false;Engine.log('info','HEALTHY_RUNNING');}});");
  for (const [name, value] of Object.entries(files)) put("mods/core/" + name, value);
  if (gameVersion) put("whatever.wproject", `schema_version=2
mods=["mods/core","mods/observer"]
[build]
number=37
${discordApplicationId ? `[platform.discord]\napplication_id="${discordApplicationId}"` : ""}
`);
  const game = gameVersion ? ["--project", project] : ["--mods", join(project, "mods")];
  const active = spawnCaptured([player, "--mode", "server", ...game], {
    cwd: directory,
    env: {
      WHATEVER_BACKGROUND_TEST: "1", WHATEVER_TEST_STORAGE: join(project, "storage"),
      WHATEVER_SCRIPT_VM: jsc ? "jsc-trusted" : "wasm",
      PATH: "", RUST_LOG: "whatever_engine=info", NO_COLOR: "1",
      SystemRoot: process.env.SystemRoot, WINDIR: process.env.WINDIR,
      TEMP: tmpdir(), TMP: tmpdir(),
    },
    timeout: 15_000,
  });
  let output = "";
  let finished = false;
  const reading = (async () => {
    for await (const bytes of active.stdout) {
      output += new TextDecoder().decode(bytes);
      if (!finished && output.includes(expected)) {
        finished = true;
        active.stdin.write("quit\n");
      }
    }
  })();
  try {
    const [stderr, code] = await Promise.all([text(active.stderr), active.exited, reading]);
    if (code !== 0 || !finished) throw Error(`Portable player exited ${code}\n${output}\n${stderr}`);
    if (jsc) expect(output).toContain("JavaScriptCore enabled for trusted mods");
    return output;
  } finally {
    if (active.exitCode === null) { active.kill(); await active.exited; }
    rmSync(project, { recursive: true, force: true });
  }
}

test("Orchestra scopes, scores and isolated module workers run inside the portable player", async () => {
  const log = await run(`import { Engine, Orchestra, Cancelled, Scene, Component } from '@whatever-engine/api';
import { triple, sum, total, forbidden, broken, copy, read } from "./jobs.ts";
function check(test, name) { if (!test) throw Error(name); }
export class Fish extends Component {}
globalThis.localFlag=42;
Engine.on('init', async () => {
  try {
    const result = await Orchestra.ensemble(async scope => {
      const a = scope.perform(triple, 3);
      const b = scope.perform(triple, 4);
      return scope.perform(sum, a, b);
    });
    check(result === 21, "fan-in");
    check(Orchestra.musicians>=1 && Orchestra.musicians<=32 && Orchestra.latest().musicians===Orchestra.musicians, "automatic width");
    const many=await Orchestra.map(Array.from({length:128},(_,i)=>i),triple);
    check(many.every((v,i)=>v===i*3) && Orchestra.latest().jobs===32, "wide map");
    check(await Orchestra.reduce(many,sum,0)===24384,"wide reduce");
    const graph = Orchestra.score((s,x) => s.add(sum, s.add(triple,x), s.add(triple, x)));
    const job=graph.play(7);
    check(await job === 42 && await graph.play(2) === 12, "reusable score");
    const tasks=Array.from({length:9},(_,i)=>graph.play(i));
    check(await tasks[8].then(()=>false,e=>String(e).includes("queue full")), "backpressure");
    check((await Promise.all(tasks.slice(0,8))).join(",")==="0,6,12,18,24,30,36,42", "queue drain");
    const stale=graph.play(8,undefined,{supersede:"path"});
    const latest=graph.play(9,undefined,{supersede:"path", urgency:"urgent"});
    check(await latest===54 && stale.status==="cancelled", "superseded score");
    const helper=Orchestra.composition("scripts/helper.ts","helper");
    check(await helper.play(11)===33, "named export");
    check(await triple.play(1)===3, "module switch");
    check(job.stats.jobs===3 && job.stats.peak>=1 && job.stats.startMs[2]>=job.stats.startMs[0]+job.stats.jobMs[0]-0.00001,"timings");
    const chord = await Orchestra.chord({a:triple.schedule(2), b:triple.schedule(3)}).finale(total).play();
    check(chord===15, "chord");
    const mapped=await Orchestra.map([1,2,3,4], triple);
    check(await Orchestra.reduce(mapped,sum,0)===30, "map/reduce");
    const original=new Float32Array([1,2,3]);
    const shared=Orchestra.harmony(original);
    original[1]=7;
    const buffer=await copy.play(shared);
    check(buffer instanceof Float32Array && buffer[1]===3 && original[1]===7, "data isolation");
    shared.release();
    const baton=Orchestra.pass(original);
    await copy.play(baton);
    check(await copy.play(baton).then(()=>false,()=>true), "baton reuse");
    check(await read.play()===0, "module isolation");
    const stop=Orchestra.play(async scope=>{await scope.rest(1500);throw Error("cancelled job resumed");});
    stop.cancel();await stop.join();check(stop.status==="cancelled","cancel");
    const fish=Scene.createEntity().setComponent(new Fish());
    const task=fish.getComponent(Fish).orchestra.rest(1000);
    fish.destroy();
    check(await task.then(()=>false,e=>e instanceof Cancelled), "component destruction");
    const caught=await Orchestra.ensemble(async scope=>{
      scope.perform(broken);
      await scope.rest(3000);
    }).then(()=>false,e=>String(e).includes("test fault"));
    check(caught, "failure did not cancel siblings");
    await Orchestra.supervise(async scope=>{
      const denied=scope.perform(forbidden);
      check(await scope.perform(triple,5)===15, "supervisor");
      check(await denied.then(()=>false,()=>true), "worker reached ECS");
    });
    const repeat=Orchestra.refrain(60,()=>{});
    await Orchestra.rest(50);repeat.cancel();await repeat.join();
    Engine.log("info","ORCHESTRA_TEST OK");
  } catch(e) {Engine.log("error","ORCHESTRA_TEST FAIL "+e);}
});`,{"scripts/jobs.ts":`import { Orchestra, Scene } from "@whatever-engine/api";
import { helper } from "./helper.ts";
export const triple = Orchestra.compose((n:number) => helper(n));
export const sum = Orchestra.compose((a:number,b:number) => a+b);
export const total = Orchestra.compose(({a,b}) => a+b);
export const broken=Orchestra.compose(()=>{throw Error("test fault");});
export const forbidden=Orchestra.compose(()=>Scene.createEntity().id);
export const copy=Orchestra.compose((a:Float32Array)=>{a[1]++;return a;});
export const read=Orchestra.compose(()=>Number(globalThis.localFlag??0));`,
    "scripts/helper.ts":"export function helper(x:number){return x*3;}"}, "ORCHESTRA_TEST");
  expect(log).toContain("ORCHESTRA_TEST OK");
});

test("native screen panels, lens settings and light modes survive live edits and cloning", async () => {
  await run(`import { Engine, Scene, BuiltInComponents as C } from '@whatever-engine/api';
Engine.on('init', () => {
  const bar = Scene.addScreenPanel({ text: "Parent", anchor:[0.5, 1], surfaceScale: 2 });
  const layer = bar.getComponent(C.ScreenPanel)!;
  if (layer.surfaceScale !== 2) throw Error("missing surface density");
  layer.surfaceScale = 1.5;
  const child = Scene.addScreenPanel({ text: "Child", borderWidth: 1, circle: true, order: 2 }).setParent(bar);
  const view = child.getComponent(C.ScreenPanel)!;
  if (!view.circle || layer.circle) throw Error("circle option");
  view.offset[0] = 17;
  view.text = "Saved";
  if(child.getComponent("core:screen_panel")?.offset[0] !== 17) throw Error("live panel");
  const copy = bar.clone({recursive:true});
  if(copy.getComponent(C.ScreenPanel)?.surfaceScale !== 1.5) throw Error("clone surface");
  if(copy.getChildren()[0]?.getComponent(C.ScreenPanel)?.text !== "Saved") throw Error("clone panel");
  bar.setEnabled(false);
  if(child.getActive() || !copy.getActive()) throw Error("panel activation");
  const lamp = Scene.addSpotLight([0,2,0], {mode:"mixed",outerDegrees:22,shadows:true});
  const live = lamp.getComponent(C.SpotLight)!;
  if(!live.shadows) throw Error("missing live spot shadows");
  lamp.setComponent(new C.SpotLight({mode:"realtime"}));
  if(live.mode !== "realtime" || live.shadows) throw Error("stale light mode");
  const point=Scene.addPointLight([0,2,1]).getComponent(C.PointLight)!;
  if(point.shadows) throw Error("shadows must default off");
  point.shadows=true;
  if(!point.shadows) throw Error("missing live point shadows");
  const camera = Scene.createEntity().setComponent(new C.Camera({msaa:4,postShader:"core://lens.wgsl"}));
  const lens = camera.getComponent(C.Camera)!;
  if(lens.postParams.length !== 8 || lens.postParams.some(v=>v!==0)) throw Error("camera defaults");
  lens.postParams=[1,2,3,4,5,6,7,-0.5];
  if(camera.getComponent(C.Camera)?.postParams[7] !== -0.5) throw Error("camera params");
  lens.msaa = 1;
  lens.postShader = null;
  if(lens.msaa !== 1 || lens.postShader !== null) throw Error("stale camera");
  const volume=Scene.addLightVolume([0,1,2],{spacing:0.25});
  if(volume.getComponent(C.LightVolume)?.spacing !== 0.25) throw Error("volume");
  Engine.log("info","PORTABLE_OK");
});`);
});

test("a relocated player compiles raw TypeScript, local ESM and JSON with an empty PATH", async () => {
  const source = `import {Component,Engine,Scene,BuiltInComponents as C,Physics} from '@whatever-engine/api';
import {answer} from './answer.ts';
import config from './config.json';
import common from './helper.cjs';
let destroyed=0;
export class Counter extends Component {value=0; award(n:number){this.value+=n;} override destroy(){if(this.value!==42)throw Error('cleanup field read');destroyed++;}}
export class Caller extends Component {session:Counter|null=null; call(){this.session?.award(answer);}}
export class SelfRemoving extends Component {override start(){this.entity.destroy();} override tick(){throw Error('removed component ticked');}}
Engine.on('init',()=>{
  if(answer!==config.answer || common.answer!==42 || Engine.mode!=='server')throw Error('sources or mode');
  const a=Scene.createEntity().setComponent(new C.Transform()).setComponent(new Counter());
  const t=a.getComponent('core:transform')!;
  t.position[0]=4;
  if(a.getComponent('core:transform')!.position[0]!==4)throw Error('delayed nested write');
  t.addX(3);
  if(t.position[0]!==7)throw Error('native helpers');
  const retained=Scene.snapshot();
  a.move([9,0,0]);
  if(t.position[0]!==9||retained.get(a.id)!.components['core:transform'].position[0]!==7)throw Error('live/snapshot');
  const child=Scene.createEntity().setComponent(new C.Transform()).setParent(a);
  const childX=()=>child.getComponent("core:world_transform")!.position[0];
  if(childX()!==9)throw Error("initial child pose");
  a.editComponent("core:transform", pose=>{pose.position[0]=11;});
  if(childX()!==11)throw Error("cached child ignored parent edit");
  child.setParent(null);
  if(childX()!==0)throw Error("cached child ignored reparent");
  const b=Scene.createEntity(); const c=new Caller();c.session=a.getComponent(Counter);b.setComponent(c);
  b.getComponent(Caller)!.call();
  if(!(b.getComponent(Caller)!.session instanceof Counter))throw Error('component reference prototype');
  if(a.getComponent(Counter)!.value!==42)throw Error('component callback delayed');
  const stale=t.position;
  a.removeComponent('core:transform').setComponent(new C.Transform());
  let rejected=false;try{stale[0]=3;}catch{rejected=true;}
  if(!rejected)throw Error('stale handle');
  if(Physics.world().castRay([0,10,0],[0,-1,0],{maxDistance:20})!==null)throw Error('synchronous raycast');
  const rail = Scene.createEntity().move([3,1,1]).setComponent(
    new Physics.Collider({body:null,shape:Physics.Shape.box({size:[.06,1,1]})})
  );
  const probe = Physics.Shape.sphere(.3);
  const overlap = Physics.world().intersectShape([2.76,1,1],probe);
  if(overlap?.collider.id!==rail.id || overlap.body!==null)throw Error('shape overlap');
  if(Physics.world().intersectShape([2.76,1,1],probe,{excludeCollider:rail}))throw Error('excluded rail');
  rail.destroy();
  if(Physics.world().intersectShape([2.76,1,1],probe))throw Error('stale overlap');
  const world = Physics.defaultWorld.resolve();
  const prop = Scene.createEntity().move([1,2,3]).setComponent(Physics.RigidBody.dynamic({world}));
  if(!Physics.world(world).nonFixedBodies().some(e=>e.id===prop.id)) throw Error("missing movable body");
  prop.editComponent("core:rigid_body", draft => {
    if(draft.world?.id !== world.id) throw Error("missing physics world in draft");
    draft.type = "fixed";
  });
  if(prop.getComponent("core:rigid_body")?.type !== "fixed" ||
     Physics.body(prop).state().world.id !== world.id) throw Error("lost physics world");
  prop.destroy();
  a.destroy();
  if(destroyed!==1)throw Error('component cleanup was delayed');
  Scene.createEntity().setComponent(new SelfRemoving());
  if([typeof process,typeof require,typeof fetch,typeof WebSocket,typeof Worker].some(v=>v!=='undefined'))throw Error('ambient capability');
  Engine.log('info','PORTABLE_OK');
});`;
  const output = await run(source, { "scripts/answer.ts": "export const answer:number=42;", "scripts/config.json": '{"answer":42}', "scripts/helper.cjs": "module.exports = require('./config.json');" });
  expect(output).not.toContain("mod initialization failed");
  expect(output).not.toContain("removed component ticked");
});

test("CommonJS helpers expose default and named values alongside ESM with local require", async () => {
  await run(`import {Engine} from "@whatever-engine/api";
    import config, {answer} from "./settings.cjs";
    import {twice} from "./mixed.ts";
    Engine.on("init", () => {
      if (answer !== 21 || config.answer !== answer || twice !== 42) throw Error("module interop");
      Engine.log("info", "PORTABLE_OK");
    });`, {
    "scripts/settings.cjs": "module.exports = {answer:21};",
    "scripts/mixed.ts": "export const twice:number = require('./settings.cjs').answer * 2;",
  });
});

test("source changes compile on the destination machine and do not reuse stale transforms", async () => {
  for (const answer of [13, 29]) {
    const output = await run(`import {Engine} from '@whatever-engine/api';import {value} from './value.ts';
Engine.on('init',()=>{Engine.log('info','PORTABLE_OK '+value);});`, {
      "scripts/value.ts": `export const value:number=${answer};`,
    });
    expect(output).toContain("PORTABLE_OK " + answer);
  }
});

test.each(["node:fs", "node:child_process", "some-package", "../../outside.ts", "https://example.com/code.js"])(
  "the native module loader rejects %s", async specifier => {
    const output = await run(`import '${specifier}';`, {}, "mod initialization failed");
    expect(output).toContain("mod initialization failed");
  },
);

test("modules share live exports, support dynamic imports and reject outside sources", async () => {
  await run(`import {Engine} from "@whatever-engine/api";
    import {count, increment} from "./counter";
    Engine.on("init", async () => {
      increment();
      const other = await import("./counter.ts");
      if (count !== 1 || other.count !== 1 || other.echo() !== 1) throw Error("module identity");
      let denied = false;
      try { await import("../../outside.js"); } catch { denied = true; }
      if (!denied) throw Error("escaped module root");
      Engine.log("info","MODULES_OK");
    });`, {
      "scripts/counter.ts": "export {echo} from './echo'; export let count=0; export function increment(){count++}",
      "scripts/echo.ts": "import {count} from './counter'; export function echo(){return count}",
    }, "MODULES_OK");
});

// Only the packaged Windows JSC has private watchdog and rejection hooks.
// Never feed an infinite loop to the public Apple JavaScriptCore API.
const systemJsc = jsc && process.platform === "darwin";
test.skipIf(!systemJsc)("system JavaScriptCore reports the native backend without private heap counters", async () => {
  await run(`import { Engine, Profiler } from "@whatever-engine/api";
    Engine.on("init", () => {
      const memory = Profiler.memory();
      if (memory.backend !== "jsc" || memory.heapUsedBytes !== null || memory.heapCapacityBytes !== null)
        throw Error("unexpected system JavaScriptCore profile");
      Engine.log("info", "PORTABLE_OK");
    });`);
});

test.skipIf(systemJsc)("a runaway mod hits its execution limit while another mod keeps running", async () => {
  const output = await run(`import {Engine} from '@whatever-engine/api';Engine.on('tick',()=>{while(true){}});`, {}, "mod execution failed");
  expect(output).toContain("mod execution failed");
  expect(output).toContain("HEALTHY_RUNNING");
  expect(output).toContain("simulation stopped");
});

test.skipIf(systemJsc)("an unhandled rejection faults only its owner", async () => {
  const output = await run(`import {Engine} from "@whatever-engine/api";
    Engine.on("tick",()=> { Promise.reject(new Error("rejection sentinel")); });`,
    {}, "mod execution failed");
  expect(output).toContain("rejection sentinel");
  expect(output).toContain("HEALTHY_RUNNING");
});

test.skipIf(systemJsc)("repeated microtasks cannot monopolize the simulation", async () => {
  const output = await run(`import {Engine} from "@whatever-engine/api";
    function again(){queueMicrotask(again)}
    Engine.on("tick",again);`, {}, "mod execution failed");
  expect(output).toContain("HEALTHY_RUNNING");
});

test("typed movement respects view offsets and rejects malformed rows", async () => {
  await run(`import {Engine, Scene} from "@whatever-engine/api";
    Engine.on("init", () => {
      const entity = Scene.createEntity().move([1, 2, 3]);
      const [index, generation] = entity.id.split(":").map(Number);
      const data = new Uint8Array(29);
      const view = new DataView(data.buffer, 5, 20);
      view.setUint32(0, index, true);
      view.setUint32(4, generation, true);
      view.setFloat32(8, 41, true);
      __moveMany(data.subarray(5, 25));
      let rejected = false;
      try { __moveMany(data.subarray(5, 24)); } catch { rejected = true; }
      if (!rejected || entity.getComponent("core:transform").position[0] !== 41)
        throw Error("wrong subview");
      Engine.log("info", "VIEW_OK");
    });`, {}, "VIEW_OK");
});

test("a caught host budget error still faults the offending mod", async () => {
  const output = await run(`import { Engine } from "@whatever-engine/api";
    Engine.on("tick", () => {
      try { __commitColumns("{}", new Float64Array(100000)); } catch {}
      try { __engineCall('{"op":"clock"}'); } catch {}
    });`, {}, "mod execution failed");
  expect(output).toContain("budget exhausted");
  expect(output).toContain("HEALTHY_RUNNING");
});

test("an embedded mod can atomically replace a save and read empty server input",async()=>{
  await run(`import {Engine,File,Input} from "@whatever-engine/api";
    Engine.on("init",async()=>{
      const text = JSON.stringify({value:"hé 🪁 水".repeat(4096)});
      try { await File.write("../../mods/forbidden.wmod",text); throw Error("escaped storage"); }
      catch (e) { if (String(e).includes("escaped storage")) throw e; }
      await File.write("checks/atomic.txt",text);
      if(await File.read("checks/atomic.txt")!==text)throw Error("UTF-8 file round trip");
      await File.writeAtomic("checks/atomic.txt","two");
      if(await File.read("checks/atomic.txt")!=="two" || Input.gamepads.length)throw Error("save or input");
      await File.writeAtomic("checks/nested/other.txt","three");
      if(JSON.stringify(await File.list("checks")) !== '["atomic.txt"]') throw Error("non-recursive list");
      if(JSON.stringify(await File.list("checks",true)) !== '["nested"]') throw Error("directory list");
      await File.delete("checks/atomic.txt");
      await File.delete("checks/nested/other.txt");
      if((await File.list("checks")).length || (await File.list("absent")).length) throw Error("empty list");
      Engine.log("info","PORTABLE_OK");
    });`);
});

test("typed component pages, write visibility and ordered position batches survive multiple ticks", async () => {
  const game = `import { Engine, Scene, Component, Type, field, BuiltInComponents as C } from "@whatever-engine/api";
    let disposed = 0;
    export class Stats extends Component {
      hp = field(Type.I32.with({ min: 0, max: 100 }), 10);
      history = field(Type.Array(Type.F64), [1, 2, 3]);
      active = true;
      speed = 1.5;
      points = field(Type.VarInt, 0);
      name = "初";
      override destroy() { disposed++ }
    }
    function rejects(fn: () => unknown) {
      try { fn() } catch { return }
      throw Error("expected rejection");
    }
    let a, b, held, step = 0;
    Engine.on("init", () => {
      a = Scene.createEntity().setComponent(new Stats()).addTag("probe");
      b = Scene.createEntity().setParent(a).setComponent(new C.Transform()).setComponent(new Stats());
      const dead = Scene.createEntity();
      const batch = Scene.positionBatch([a, b]);
      batch.set(0, 3, 4, 5);
      rejects(() => batch.commit());
      if (a.hasComponent("core:transform")) throw Error("partial writes");
      batch.set(1, 1, 2, 3).commit();
      if (b.getComponent("core:world_transform").position[0] !== 4) throw Error("initial batch");
      batch.set(0, 5, 4, 3).commit();
      if (b.getComponent("core:world_transform").position[0] !== 6) throw Error("stale ancestry");

      const stale = Scene.positionBatch([a, dead]).set(0, 40, 1, 1).set(1, 1, 1, 1);
      dead.destroy();
      Scene.createEntity();
      rejects(() => stale.commit());
      rejects(() => batch.set(2, 1, 2, 3));
      rejects(() => batch.set(1, Infinity, 1, 1).commit());
      if (a.getComponent("core:transform").position[0] !== 5) throw Error("bad batch changed first row");
      Scene.positionBatch([]).commit();
      Scene.positionBatch([a, a]).set(0, 2, 0, 0).set(1, 7, 0, 0).commit();
      if (a.getComponent("core:transform").position[0] !== 7) throw Error("duplicate order");
    });
    Engine.on("tick", () => {
      const s = a.getComponent(Stats);
      if (++step === 1) {
        held = s;
        const before = Scene.snapshot();
        s.hp = 71;
        s.active = false;
        s.speed = -0.25;
        s.points = -5;
        if (s.hp !== 71 || s.active || s.speed !== -0.25 || s.points !== -5) throw Error("scalar write");
        if (before.get(a.id).components["core:Stats"].hp !== 10 ||
            Scene.snapshot().get(a.id).components["core:Stats"].hp !== 71) throw Error("snapshot consistency");
        rejects(() => { s.hp = 120 });
        rejects(() => { s.hp = 1.25 });
        a.move([8, 1, 1]);
        if (s.hp !== 71 || s.history[1] !== 2) throw Error("lost cached row");
      } else if (step === 2) {
        if (s !== held || s.hp !== 71 || s.active || s.speed !== -0.25 || s.points !== -5 ||
            b.getComponent(Stats).hp !== 10) throw Error("scalar sync");
        s.name = "次";
        let detached;
        a.editComponent(Stats, d => { detached = d; d.history[1] = 7 });
        detached.history[1] = 9;
        rejects(() => a.editComponent(Stats, d => { d.history[1] = 10; throw Error("cancel"); }));
        if (s.history[1] !== 7) throw Error("draft escaped");
        a.editComponent(Stats, d => { d.hp = 50; d.speed = 2 });
      } else if (step === 3) {
        if (s.hp !== 50 || s.history[1] !== 7 || s.name !== "次" || s.speed !== 2) throw Error("mixed delta");
        a.removeComponent(Stats).setComponent(new Stats());
        rejects(() => { held.hp = 1 });
        if (disposed !== 1) throw Error("unrelated removal");
      } else if (step === 4) {
        if (s.hp !== 10 || s === held) throw Error("stale incarnation");
        a.destroy();
        if (disposed !== 3) throw Error("descendant removal");
        Engine.log("info", "PAGES_OK");
      }
    })`;
  const observer = `import { Engine, Scene } from "@whatever-engine/api";
    let step = 0;
    Engine.on("tick", () => {
      const e = Scene.findByTag("probe")[0];
      if (++step <= 3) {
        if (!e || e.getComponent("core:Stats").hp !== [0, 71, 50, 10][step] ||
            e.getComponent("core:transform").position[0] !== 8) throw Error("cross-mod state at tick " + step);
        if (step === 3) Engine.log("info", "OBSERVER_OK");
      }
    })`;
  const output = await run(game, {}, "PAGES_OK", observer);
  expect(output).toContain("OBSERVER_OK");
  expect(output).not.toContain("mod execution failed");
});

test("live queries and numeric batches preserve instance, hierarchy and validation semantics", async () => {
  const script = `import { Engine, Component, Scene, Type, field, BuiltInComponents as C } from "@whatever-engine/api";
    let ticks = 0, stopped = 0;
    export class Stats extends Component {
      health = field(Type.I32.with({min:0,max:100}),10);
      active = true;
      speed = 0.25;
      label = "persist";
      override destroy() { stopped++ }
    }
    function check(ok, label) { if (!ok) throw Error(label) }
    function rejects(fn) { try { fn() } catch { return } throw Error("expected rejection") }
    const list = () => Scene.query([Stats, "core:transform"]);
    let query, a, b, parent, held, old, sample;
    Engine.on("init", () => {
      parent = Scene.createEntity().move([1,0,0]);
      a = Scene.createEntity().move([2,0,0]).setParent(parent).setComponent(new Stats());
      b = Scene.createEntity().move([3,0,0]).setComponent(new Stats());
      query = Scene.createQuery({
        x:["core:transform","x"], y:["core:transform","y"], health:[Stats,"health"],
        speed:[Stats,"speed"], active:[Stats,"active"],
      });
      rejects(() => Scene.createQuery({name:[Stats,"label"]}).read());
      rejects(() => Scene.createQuery({a:[Stats,"speed"],b:[Stats,"speed"]}).read());
      check(list().length===2, "first query");
    });
    Engine.on("tick", () => {
      if (++ticks === 1) {
        const rows=list();
        held=rows[0].components["core:transform"].position;
        old=rows[0].components["core:Stats"];
        check(held[0]===2 && old.health===10,"first row");
        check(a.getComponent("core:world_transform").position[0]===3,"initial world pose");
        const batch=query.read();
        check(batch.count===2 && batch.ids[0]===a.id && batch.ids[1]===b.id,"ordered IDs");
        const c=batch.columns;
        check(c.health instanceof Float64Array && c.speed[1]===0.25 && c.active[0]===1,"column types");
        c.x[0]=6;
        c.y[1]=7;
        c.health[0]=34;
        c.speed[1]=1.25;
        c.active[1]=3;
        rejects(()=>batch.commit());
        check(held[0]===2 && old.health===10,"partial commit");
        c.active[1]=0;
        c.health[1]=101;
        rejects(()=>batch.commit());
        c.health[1]=20;
        c.y[1]=Infinity;
        rejects(()=>batch.commit());
        c.y[1]=7;
        batch.commit();
        rejects(()=>batch.commit());
        check(held[0]===6 && old.health===34 && old.label==="persist","live handles");
        check(a.getComponent("core:world_transform").position[0]===7,"stale world pose");
        check(list()[1].components["core:transform"].position[1]===7,"updated query");
        check(!b.getComponent(Stats).active && b.getComponent(Stats).speed===1.25,"mixed types");
        check(query.read().columns.health[0]===34,"same-turn read");
        sample=query.read();
      } else if (ticks===2) {
        check(query.read().columns.health[0]===34 && old.health===34,"next tick");
        old.health=13;
        rejects(()=>sample.commit());
        check(query.read().columns.health[0]===13,"scalar overlay");
        sample=query.read();
        a.move([4,0,0]);
        rejects(()=>sample.commit());
        check(held[0]===4 && list()[0].components["core:transform"].position[0]===4,"pose refresh");
        parent.move([5,0,0]);
        check(a.getComponent("core:world_transform").position[0]===9,"parent movement");
        parent.setEnabled(false);
        check(list().length===1 && query.read().ids[0]===b.id,"inactive parent");
        parent.setEnabled(true);
        sample=query.read();
        a.removeComponent(Stats).setComponent(new Stats());
        rejects(()=>sample.commit());
        rejects(()=>old.health);
        check(list()[0].components["core:Stats"].health===10 && stopped===1,"reattached");
      } else if(ticks===3) {
        sample=query.read();
        a.destroy();
        const replacement=Scene.createEntity().setComponent(new Stats()).move([9,0,0]);
        rejects(()=>sample.commit());
        rejects(()=>held[0]);
        check(list().some(row=>row.entity.id===replacement.id),"reused index");
        replacement.destroy();
        b.destroy();
        check(query.read().count===0 && list().length===0,"empty batch");
        Engine.log("info","COLUMNS_OK");
      }
    });`;
  await run(script, {}, "COLUMNS_OK");
});

test("live arrays, typed query aliases and detached copies keep their contracts",async()=>{
  await run(`import {Component,Scene,BuiltInComponents as C,Engine,Mods,Physics,Profiler} from "@whatever-engine/api";
export class Example extends Component {values:number[]=[1,2,3]; count=1}
let calls=0;
const off=Engine.on("tick",()=>{calls++});
off();off();
let created;
const eq=(x,y)=>{if(JSON.stringify(x)!==JSON.stringify(y))throw Error(JSON.stringify([x,y]))};
const finish=Engine.on("tick",()=>{
  if(created){
    finish();
    const data=created.getComponent(Example).values;
    eq(Object.keys(data),["0","1","2"]);
    eq(Object.getOwnPropertyDescriptor(data,"length").value,3);
    data.splice(1,1,7,8);
    eq(data,[2,7,8,4]);
    created.removeComponent(Example);
    let stale=false;try{data.reverse()}catch{stale=true}
    if(!stale)throw Error("retained stale array accepted mutation");
    Engine.log("info","PORTABLE_OK");
    return;
  }
  const e=Scene.createEntity().setComponent(new C.Transform({position:[1,2,3]})).setComponent(new Example());
  created=e;
  const p=e.getComponent(C.Transform).position;
  eq([0 in p,3 in p,Object.hasOwn(p,5),Object.keys(p)],[true,false,false,["0","1","2"]]);
  eq(p.slice(),[1,2,3]);
  eq(p.map(x=>2*x),[2,4,6]);
  let sum=0;p.forEach(x=>sum+=x);eq(sum,6);
  const old=e.copyComponent(C.Transform);
  const snapshot=e.copyComponent(Example);
  const [a]=Scene.query({pose:C.Transform,data:Example});
  const [b]=Scene.query({where:"core:transform",other:Example});
  const [row]=Scene.query(["core:transform",Example]);
  a.pose.position[0]=4;
  eq(b.where.position,[4,2,3]);eq(row.components["core:transform"].position,[4,2,3]);eq(old.position,[1,2,3]);
  const data=a.data.values;
  data.reverse();eq(data,[3,2,1]);eq(data.pop(),1);data.push(4);data.sort();eq(b.other.values,[2,3,4]);eq(snapshot.values,[1,2,3]);
  let rejected=false;try{p.pop()}catch{rejected=true}
  if(!rejected)throw Error("accepted bad tuple");
  eq(p,[4,2,3]);
  e.editComponent(C.Transform,t=>{t.position[1]=7});eq(p,[4,7,3]);
  if(calls||!Scene.find(Scene.ref(e))||!Mods.find("core")||Mods.find("missing"))throw Error("lookup or event cleanup failed");
  if(!Physics.defaultWorld.resolve().exists)throw Error("world");
  if(!["wasm","jsc"].includes(Profiler.memory().backend))throw Error("memory");
});`);
});

test("messaging supports validated null replies, ignored requests, cancellation and unavailable peers",async()=>{
  await run(`import {Engine,Message} from "@whatever-engine/api";
let done=false;
Engine.on("tick",async()=>{
 if(done)return;
 done=true;
 const check=await Message.request("observer",{ping_data:42},{parse:v=>{if(v!==null)throw Error("expected null");return true}});
 if(!check)throw Error("bad response");
 for(const [id,expected] of [["observer","timed out"],["missing","unavailable"]]){
  let reason="";
  try{await Message.request(id,"ignore",{timeoutMs:100})}catch(error){reason=String(error)}
  if(!reason.includes(expected))throw Error("unexpected failure: "+reason);
 }
 Engine.log("info","PORTABLE_OK");
});`,{},"PORTABLE_OK",`import {Message} from "@whatever-engine/api";
const off=Message.onRequest(()=>42);off();
Message.onRequest(async({message,sourceModId,requestId})=>{
 if(sourceModId!=="core" || !requestId) throw Error("missing SDK request metadata");
 return message.ping_data===42?null:undefined;
});`);
});

test("init reports the core version and the project build number", async () => {
  await run(`import {Engine} from "@whatever-engine/api";
Engine.on("init", ({gameVersion, engineVersion, buildNumber}) => {
  if (buildNumber !== 37 || gameVersion !== "12.4.0-rc.3" || !engineVersion || gameVersion === engineVersion)
    throw Error("missing or incorrect game and engine versions");
  Engine.log("info", "PORTABLE_OK");
});`, {}, "PORTABLE_OK", undefined, "12.4.0-rc.3");
});

test("camelCase engine fields round trip without renaming mod data or exposing pending handles", async () => {
  await run(`import {Scene, Entity, Component, BuiltInComponents as C, Engine, Mods, Profiler} from "@whatever-engine/api";
export class Score extends Component {player_score = 3}
let initialized = false;
Engine.on("init", ({modId, engineVersion, gameVersion, buildNumber}) => {
  initialized = buildNumber === undefined && modId === "core" && !!engineVersion && gameVersion === "1.0.0";
});
const off = Engine.on("tick", event => {
  off();
  if (!initialized || !(event.deltaSeconds > 0) || !Number.isInteger(event.tickNumber) ||
      !event.keysPressed || !event.mouseDelta || "tick_number" in event) throw Error("events");
  const e = Scene.createEntity().setComponent(new C.Camera({fovyDegrees:61})).setComponent(new Score());
  if (e.constructor !== Entity || "get" in e || "isPending" in e || "requestQuery" in Scene) throw Error("pending");
  const camera = e.getComponent(C.Camera);
  if (camera.fovyDegrees !== 61 || "fovy_degrees" in camera) throw Error("camera read");
  camera.fovyDegrees = 62;
  e.editComponent(C.Camera, c => { c.fovyDegrees += 1 });
  e.setComponent(new C.TextRenderer({font:"core://default.ttf",shader:"core://sprite.wgsl",fontSize:18,text:"x"}));
  const row = Scene.snapshot().get(e.id).components;
  if (e.copyComponent(C.Camera).fovyDegrees !== 63 || row["core:camera"].fovyDegrees !== 63 ||
      row["core:text_renderer"].fontSize !== 18 || "font_size" in row["core:text_renderer"]) throw Error("snapshot");
  if (e.getComponent(Score).player_score !== 3 || !Mods.find("core").loadOrder ||
      typeof Profiler.memory().heapUsed !== "number" || !Number.isInteger(Profiler.runtime().tickNumber)) throw Error("metadata");
  Engine.log("info","PORTABLE_OK");
});`);
});
test("headless servers reject graphics resources in the embedded SDK", async () => {
  await run(`
    import { Engine, Graphics } from "@whatever-engine/api";
    Engine.on("init", () => {
      if (Graphics.available()) throw Error("Unexpected graphics device");
      try {
        Graphics.createBuffer({ size: 16 });
      } catch (error) {
        if (!String(error).includes("graphics requires a client")) throw error;
        Engine.log("info", "SERVER_GRAPHICS_DISABLED");
        return;
      }
      throw Error("Graphics allocation on a server");
    });
  `, {}, "SERVER_GRAPHICS_DISABLED");
});
test("game services are inert on servers in the embedded SDK", async () => {
  await run(`
    import { Achievements, Leaderboards, GameServices, Steam, GameCenter, Engine } from "@whatever-engine/api";
    Engine.on("init", () => {
      if (GameServices.provider !== "none" || GameServices.status !== "unavailable" ||
          GameServices.ready || Achievements.status("win") !== "unavailable" ||
          Achievements.unlock("win") || Achievements.show() || Leaderboards.submit("race", 1) ||
          Leaderboards.status("race") !== "unavailable" || Steam.isSteamDeck || Steam.overlayEnabled ||
          Steam.openOverlay("friends") || GameCenter.showDashboard() || GameCenter.setAccessPointVisible(true)) {
        throw Error("Unexpected active game service");
      }
      Engine.log("info", "SERVER_GAME_SERVICES_DISABLED");
    });
  `, {}, "SERVER_GAME_SERVICES_DISABLED");
});
test("Discord is inert in a server even when the game sets a public application ID", async () => {
  await run(`
    import { Discord, Engine } from "@whatever-engine/api";
    Engine.on("init", () => {
      if (Discord.openInvite("example") !== false || Discord.available !== false || Discord.connected !== false ||
          Discord.setActivity({details:"Testing"}) !== false || Discord.clearActivity() !== false) {
        throw Error("Unexpected desktop presence in a server");
      }
      Engine.log("info", "SERVER_PRESENCE_DISABLED");
    });
  `, {}, "SERVER_PRESENCE_DISABLED", undefined, "1.0.0", "123456789012345678");
});
