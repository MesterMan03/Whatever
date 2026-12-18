import { Component, Type, field, BuiltInComponents, Engine, Entity, EntityRef, Physics, Scene, type ComponentSnapshot } from "@whatever-engine/api";
import { Input, Time, PressedKeys, type KeyCode } from "@whatever-engine/api";
import { Orchestra, type Performance, type OrchestraStats } from "@whatever-engine/api";

import { Graphics } from "@whatever-engine/api";

function graphicsTypes() {
  const values = new Float32Array(20);
  const buffer = Graphics.createBuffer({size: values.byteLength, data: values});
  const texture = Graphics.createTexture({width: 4, height: 4});
  texture.writeRegion({x: 0, y: 1, width: 1, height: 1}, new Uint8Array(4));
  const surface = Graphics.createSurface({name:"core:tile", texture, sampler:Graphics.createSampler()});
  const feed: string = surface.name;
  const depth = Graphics.createRenderTarget({width: 4, height: 4, format: "depth32float"});
  const pipeline = Graphics.createPipeline({
    shader: "core://shaders/strip.wgsl", topology: "triangle-strip", bindings: ["texture"],
    buffers: [{stride: 80, stepMode: "instance", attributes: [{location: 0, format: "float32x4", offset: 0}]}],
  });
  const pass = Graphics.createRenderPass({depth, update: "manual", draws: [
    {pipeline, buffers: [buffer], bindings: [texture], vertexCount: 6, instanceCount: 1},
  ]});
  pass.setDraws([{pipeline, buffers: [buffer], bindings: [texture], indices: {buffer, count: 4}}]);
  pass.invalidate();
  // @ts-expect-error Choose one draw range.
  pass.setDraws([{pipeline, vertexCount: 3, indices: {buffer, count: 4}}]);
  // @ts-expect-error A sampled texture is not a render attachment.
  Graphics.createRenderPass({color: texture, draws: []});
  const compute = Graphics.createComputePipeline({shader: "core://shaders/update.wgsl", bindings: ["writeStorage"]});
  Graphics.createComputePass({pipeline: compute, bindings: [buffer], groups: [1,1,1]});
  // @ts-expect-error Compute kernels cannot be used as raster pipelines.
  pass.setDraws([{pipeline: compute, vertexCount: 3}]);
}

export const square = Orchestra.compose((a: number) => a * a);
export const add = Orchestra.compose((a: number, b: number) => a + b);
export const combine = Orchestra.compose(({ a, b }: { a: number; b: number }) => a + b);
async function checkOrchestra(owner: Component): Promise<number> {
  const score = Orchestra.score<number, number>((s, x) => s.add(add, s.add(square, x), x));
  const job: Performance<number> = score.play(3, owner.orchestra, { urgency: "urgent" });
  const sum: number = await Orchestra.chord({ a: square.schedule(2), b: square.schedule(3) })
    .finale(combine).play();
  const timing: OrchestraStats | undefined = job.stats;
  const total: number = await Orchestra.ensemble(async scope => {
    const first = scope.perform(square, Orchestra.harmony(sum));
    return scope.play(add, first, job);
  });
  // @ts-expect-error The argument must match the composition's input.
  square.play("wrong");
  // @ts-expect-error Snapshot values must match the receiving composition.
  square.play(Orchestra.harmony("wrong"));
  // @ts-expect-error Only the owning scope coordinates asynchronous work.
  Orchestra.compose(async (value: number) => value * value);
  // @ts-expect-error Thread selection belongs to the Conductor.
  score.play(3, owner.orchestra, { musician: 1 });
  // @ts-expect-error The dependency must supply a number.
  Orchestra.score<string, number>((s, input) => s.add(square, input));
  return total + (timing?.jobs ?? 0);
}

class ReferencedSession extends Component {
  score = 0;
  award(amount: number): void { this.score += amount; }
}
class ReferencingPickup extends Component {
  session: ReferencedSession | null = null;
  explicit = field(Type.Nullable(Type.Component(ReferencedSession)), null);
  collect(): void { this.session?.award(10); this.explicit?.award(10); }
}
function checkComponentReferenceTypes(pickup: ReferencingPickup, entity: Entity): void {
  const linked: ReferencedSession | null = entity.getComponent(ReferencingPickup)?.session ?? null;
  linked?.award(10);
  // @ts-expect-error A component field requires the component, not its owning entity.
  pickup.session = entity;
  // @ts-expect-error Explicit component descriptors retain behavior method signatures.
  pickup.explicit?.award("ten");
}

function testColumns(): void {
  const batch = Scene.createQuery({ x: ["core:transform", "x"], score: [ReferencedSession, "score"] }).read();
  const scores: Float64Array = batch.columns.score;
  if (batch.count) batch.columns.x[0] = scores[0]!;
  // @ts-expect-error Only requested fields exist.
  batch.columns.speed;
  // @ts-expect-error Position selectors must name one of the three axes.
  Scene.createQuery({ w: ["core:transform", "w"] });
  batch.commit();
}

function readCurrentTick(): void {
  const delta: number = Time.deltaSeconds;
  const tick: number = Time.tickNumber;
  const held: boolean = Input.isPressed("KeyW");
  const alternative: boolean = Input.isAnyPressed("KeyW", "ArrowUp");
  const chord: boolean = Input.areAllPressed("ControlLeft", "KeyS");
  const modifiers: boolean[] = [Input.isShiftPressed(), Input.isControlPressed(), Input.isAltPressed(), Input.isSuperPressed()];
  const snapshot: PressedKeys = Input.keysPressed;
  const mouse: readonly [number, number] = Input.mouseDelta;
  const capture: boolean = Input.mouseCaptured;
  const firing: boolean = Input.isMouseButtonDown("Left");
  const click: boolean = Input.wasMouseButtonPressed("Right");
  // @ts-expect-error Physical mouse button names are typed.
  Input.isMouseButtonDown("left");
  // @ts-expect-error Mouse button snapshots are readonly.
  Input.mouseButtons.push("Left");
  // @ts-expect-error Mouse button snapshots are owned by the engine.
  Input.mouseButtonsPressed = [];
  void [firing, click];
  // @ts-expect-error Shared input queries reject misspelled key codes.
  Input.isPressed("ArrowUP");
  // @ts-expect-error Timing belongs to the engine.
  Time.deltaSeconds = 1;
  // @ts-expect-error The tick number is read-only.
  Time.tickNumber = 1;
  // @ts-expect-error Held key snapshots are read-only.
  Input.keysPressed = new PressedKeys();
  // @ts-expect-error Capture state is read-only.
  Input.mouseCaptured = true;
  // @ts-expect-error Mouse data is read-only, including tuple elements.
  Input.mouseDelta[0] = 1;
  // @ts-expect-error Shared helpers cannot be replaced.
  Input.isShiftPressed = () => true;
  void [delta, tick, held, alternative, chord, modifiers, snapshot, mouse, capture];
}

export class InputReader extends Component {
  override tick(): void { readCurrentTick(); }
}

Engine.on("tick", ({ keysPressed }) => {
  const snapshot: PressedKeys = keysPressed;
  const binding: KeyCode = "KeyW";
  const held: boolean = keysPressed.isPressed(binding);
  const alternative: boolean = keysPressed.isAnyPressed("KeyW", "ArrowUp");
  const chord: boolean = keysPressed.areAllPressed("ControlLeft", "KeyS");
  const shift: boolean = keysPressed.isShiftPressed();
  const control: boolean = keysPressed.isControlPressed();
  const alt: boolean = keysPressed.isAltPressed();
  const superKey: boolean = keysPressed.isSuperPressed();
  const legacy: boolean = keysPressed.includes("Space");
  const codes: readonly KeyCode[] = keysPressed.toArray();
  const iterated: KeyCode[] = [...keysPressed];
  const supported: KeyCode[] = ["Digit9", "NumpadEnter", "F12", "IntlBackslash", "AudioVolumeUp"];
  // @ts-expect-error Key names use physical codes, not character strings.
  keysPressed.isPressed("W");
  // @ts-expect-error Typos are rejected in every query helper.
  keysPressed.isAnyPressed("KeyW", "ArrowUP");
  // @ts-expect-error Chords also require valid physical codes.
  keysPressed.areAllPressed("Ctrl", "KeyS");
  // @ts-expect-error Existing includes checks also get typed key names.
  keysPressed.includes("shift");
  // @ts-expect-error Snapshots cannot be mutated as arrays.
  keysPressed.push("KeyW");
  // @ts-expect-error Exposed arrays are read-only too.
  keysPressed.toArray().push("KeyW");
  void [snapshot, held, alternative, chord, shift, control, alt, superKey, legacy, codes, iterated, supported];
});

const loadedScene: import("@whatever-engine/api").LoadedScene = Scene.loadScene("fixture://main");
void ((scene: import("@whatever-engine/api").LoadedScene) => {
  const entity: Entity = scene.get("camera");
  const entities: Entity[] = scene.entities();
  const count: number = scene.entityCount;
  const time: number = scene.loadTime;
  void [entity, entities, count, time];
})(loadedScene);

const parent = Scene.createEntity();
const inherited = parent.getComponent("core:world_transform");
if (inherited) {
  // @ts-expect-error Derived world transforms remain read-only.
  inherited.position[0] = 3;
  // @ts-expect-error Derived values expose fields rather than mutating class helpers.
  inherited.setX(3);
}
const child = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform())
  .setParent(parent)
  .move([1, 2, 3]);

const entity: Entity = child;
// @ts-expect-error Creation returns a plain Entity.
child.get();
// @ts-expect-error There is no deferred creation state.
child.isPending;
// @ts-expect-error Use synchronous component access.
child.requestComponent("core:transform");
// @ts-expect-error Hierarchy lookups are direct.
child.requestParent();
// @ts-expect-error Hierarchy lookups are direct.
child.requestChildren();
// @ts-expect-error Static component requests were removed too.
Scene.requestComponent(child.id, "core:transform");
// @ts-expect-error Use the synchronous query.
Scene.requestQuery(["core:transform"]);
// @ts-expect-error The current camera is read synchronously.
Engine.requestMainCamera();
// @ts-expect-error Use resolve() for the actual world.
Physics.defaultWorld.get();
// @ts-expect-error Body commands have no wait method.
Physics.body(child).wake().get();
const transform: ComponentSnapshot<BuiltInComponents.Transform> | null = child.getComponent("core:transform");
const selected: ComponentSnapshot<BuiltInComponents.Transform> | null = Scene.createEntity()
  .setComponent(new BuiltInComponents.Transform())
  .getComponent("core:transform");
const children: readonly Entity[] = child.getChildren();
const list: readonly Entity[] = Scene.listEntities();
const sprite: Entity = Scene.spawnSprite("core://sprite.png", "core://sprite.wgsl", [0, 0, 0]);

// @ts-expect-error Entity creation is synchronous.
const wrongPromise: Promise<Entity> = child;
// @ts-expect-error A component query selects the component, not the original entity.
const wrongResult: Entity = transform!;
// @ts-expect-error Built-in component setters retain their argument types.
child.setComponent("core:transform", { position: "invalid" });
// @ts-expect-error Result handles do not expose Entity methods.
transform!.setParent(null);

void [entity, selected, children, list, sprite, wrongPromise, wrongResult];

Engine.on("tick", ({ tickNumber, deltaSeconds, keysPressed }) => {
  const elapsed: number = tickNumber * deltaSeconds;
  void [elapsed, keysPressed];
});
// @ts-expect-error Only the camelCase event name is public.
Engine.on("mod_message", () => {});
// @ts-expect-error The native field name belongs to the serialized scene.
new BuiltInComponents.Camera({ fovy_degrees: 60 });

const physicsWorld=Scene.createEntity().setComponent(new Physics.World({substeps:2,rapier:{integration:{numSolverIterations:8,contactSoftness:{naturalFrequency:30}}}}));
const rigidBody=Scene.createEntity().setComponent(Physics.RigidBody.dynamic({world:physicsWorld,lockedAxes:["rotationX"],rapier:{additionalSolverIterations:4}}));
const collider=Scene.createEntity().setComponent(new Physics.Collider({body:rigidBody,shape:Physics.Shape.box({size:[1,2,3]}),mass:2}));
const hinge=Scene.createEntity().setComponent(Physics.Joint.revolute({bodyA:rigidBody,bodyB:parent,limits:{min:-1,max:1},rapier:{motors:{angularX:{targetVelocity:1}}}}));
const bodyState:Physics.BodyState=Physics.body(rigidBody).state();
const componentState:ComponentSnapshot<Physics.BodyState>|null=rigidBody.getComponent("core:rigid_body_state");
const settings:ComponentSnapshot<Physics.World>|null=physicsWorld.getComponent("core:physics_world");
const ray:Physics.RayHit|null=Physics.world(physicsWorld).castRay([0,10,0],[0,-1,0],{maxDistance:20,excludeCollider:collider});
const mutations=Physics.body(rigidBody).applyImpulse([1,0,0]).setLinearVelocity([1,0,1],{axes:["x","z"]});
const previousCamera:Entity|null=Engine.getMainCamera();Engine.setMainCamera(parent);
export class Target extends Component {
  static readonly type = "fixture:target";
  target: Entity | null = null;
  count = field(Type.I32.with({ min: 0 }), 1);
  override tick(delta: number): void { this.count += 1; }
}
const target = new Target(); target.target = rigidBody;
child.setComponent(target);
const targetResult: ComponentSnapshot<Target> | null = child.getComponent(Target);
// @ts-expect-error Arbitrary component names and JSON blobs are not component instances.
child.setComponent("fixture:random", {});
// @ts-expect-error Custom component lookups require the registered class.
child.getComponent("fixture:random");
const tags: readonly string[] = child.addTag("enemy").removeTag("dead").getTags();
const tagged: readonly Entity[] = Scene.findByTags({ all: ["enemy"], any: ["flying", "walking"], none: ["dead"] });
const hasTag: boolean = child.hasTag("enemy");
void [tags, tagged, hasTag, targetResult];
// @ts-expect-error Native state components cannot be set through the raw setter.
child.setComponent("core:rigid_body_state",{mass:3});
// @ts-expect-error Known physics components retain their configuration types.
child.setComponent("core:collider",{shape:Physics.Shape.sphere("bad")});
// @ts-expect-error Native tuning options are typed, including spelling.
new Physics.World({rapier:{integration:{numSolverInterations:4}}});
// @ts-expect-error References are entities or opaque IDs, not arbitrary objects.
new Physics.Collider({body:{index:2},shape:Physics.Shape.sphere(1)});
Physics.onEvent(event=>{const entity:Entity=event.colliderA;void entity;});
Physics.onEvent(event=>{if(event.kind==="contactForce"){const force:Physics.Vec3=event.totalForce;void force;}});
const typedRef: ComponentSnapshot<Target> | null = child.getComponent(Target);
child.setParent(Scene.ref(parent));
const editableBody=Physics.RigidBody.dynamic();editableBody.world=physicsWorld;
const editableCollider=new Physics.Collider({shape:Physics.Shape.sphere(1)});editableCollider.body=parent;
const editableJoint=Physics.Joint.fixed({bodyA:parent,bodyB:child});editableJoint.bodyB=Scene.ref(rigidBody);
Physics.body(editableCollider.body).wake();
void typedRef;
void [hinge,bodyState,componentState,settings,ray,mutations,previousCamera];

// Component handles and nested values update the engine immediately.
if (transform) transform.position[0] = 2;
// Native component methods remain available on live handles.
transform?.setX(2);
child.editComponent("core:transform", draft => { draft.position[0] = 2; });
const ordered: BuiltInComponents.Transform | null = child.copyComponent("core:transform");
void ordered;

import { AudioHandle, At, Inject, type WrapContext, Console, Message } from "@whatever-engine/api";
function currentSDK(e:Entity, wrapper:WrapContext) {
  const view=Scene.query({ pose:BuiltInComponents.Transform,session:ReferencedSession })[0];
  const x:number=view.pose.position[0];
  view.session.award(x);
  view.entity.destroy();
  // @ts-expect-error invalid query key
  Scene.query(["core:transform"])[0].components["core:typo"];
  const [row] = Scene.query([BuiltInComponents.Transform]);
  row.components["core:transform"].position[0] += 1;
  // @ts-expect-error unknown selector
  row.components["core:typo"];
  // @ts-expect-error entity is reserved for the row handle
  Scene.query({entity:ReferencedSession});
  // @ts-expect-error unknown scalar
  Scene.createQuery({miss:[ReferencedSession,"socre"]});
  // @ts-expect-error non-numeric field
  Scene.createQuery({link:[ReferencingPickup,"session"]});
  const data=e.copyComponent(ReferencedSession);
  if(data)data.score++;
  // @ts-expect-error Detached data has no behavior
  data?.award(1);
  // @ts-expect-error Draft is detached
  e.editComponent(ReferencedSession,d=>d.entity.destroy());
  // @ts-expect-error asynchronous edits cannot be committed
  e.editComponent(BuiltInComponents.Transform,async t=>{ t.position[0]++; });
  // @ts-expect-error no peer supplied
  Physics.Joint.fixed({});
  Physics.Joint.fixed({connectedBody:e});
  // @ts-expect-error AudioHandle is only a type
  const ctor=AudioHandle;
  // @ts-expect-error call hooks require invoke
  Inject("tick",At.BEFORE_INVOKE);
  // @ts-expect-error wrappers cannot cancel
  wrapper.cancel();
  // @ts-expect-error call hooks cannot cancel
  Inject("tick",At.BEFORE_INVOKE,{invoke:"play", cancellable:true});
  Console.register({name:"config",args:[{name:"speed",type:"float"},{name:"save",type:"bool",required:true}],handler(args){
    const save:boolean=args.save;
    // @ts-expect-error optional
    args.speed.toFixed();
    // @ts-expect-error spelling
    args.speeed;
    return String(save);
  }});
  const response:Promise<number>=Message.request("game","count",{parse(value){
    if(typeof value!=="number")throw Error("bad count");
    return value;
  }});
  void [response,ctor];
}
