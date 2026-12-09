import {
  Scene,
  BuiltInComponents,
  Console,
  Engine,
  Input,
  Time,
  Physics,
  type Entity,
} from "@whatever-engine/api";
import { createDemoScene, destroyDemoScene, spawnCubes, type DemoScene } from "./scene.ts";

let scene: DemoScene | undefined;
let previousCamera: Entity | null = null;
let generation = 0;
let starting = false;
let yaw = 0;
let pitch = -0.3;
const controls = Input.defineActions({
  move: Input.vector2(
    Input.keys2D({ up: "KeyW", down: "KeyS", left: "KeyA", right: "KeyD" }),
    Input.stick("left"),
  ),
  orbit: Input.vector2(Input.stick("right")),
  sprint: Input.button(
    Input.key("ShiftLeft"),
    Input.key("ShiftRight"),
    Input.padButton("leftThumb"),
  ),
  reset: Input.button(Input.key("KeyR"), Input.padButton("south")),
});
const distance = 6;

function updateCamera(): void {
  if (!scene) return;
  scene.orbit.setComponent(
    new BuiltInComponents.Transform({ position: [0, 0.45, 0] }).setEulerRadians(0, yaw, 0),
  );
  scene.camera.setComponent(
    new BuiltInComponents.Transform({
      position: [0, -Math.sin(pitch) * distance, Math.cos(pitch) * distance],
    }).setEulerRadians(pitch, 0, 0),
  );
}
async function start(seed?: number): Promise<string> {
  if (scene || starting) return "Physics playground is already active. Use physicsdemo stop first.";
  const token = ++generation;
  starting = true;
  try {
    const camera = await Engine.getMainCamera();
    if (token !== generation) return "Physics playground start cancelled.";
    previousCamera = camera;
    yaw = 0;
    pitch = -0.3;
    const loaded = await createDemoScene(seed);
    if (token !== generation) {
      destroyDemoScene(loaded);
      return "Physics playground start cancelled.";
    }
    scene = loaded;
    updateCamera();
    // Scene-local IDs resolve to ordinary live entities.
    Engine.setMainCamera(scene.camera);

    if (token !== generation) return "Physics playground start cancelled.";
    return `Physics playground ready (${seed === undefined ? "authored layout" : `seed ${seed}`}). WASD walk, Shift sprint, mouse orbit, R respawn. Controller: left stick walks, right stick orbits, left stick click sprints, south button respawns. Click the window to capture the mouse; Escape releases it. physicsdemo cubes [count] adds cubes; physicsdemo stop restores the previous camera.`;
  } finally {
    if (token === generation) starting = false;
  }
}
function stop(): string {
  generation++;
  starting = false;
  if (!scene) return "Physics playground is inactive.";
  destroyDemoScene(scene);
  scene = undefined;
  if (previousCamera) Engine.setMainCamera(previousCamera);
  else Engine.clearCamera();
  previousCamera = null;
  return "Physics playground stopped; previous camera restored.";
}
Console.register({
  name: "physicsdemo",
  description: "Components-first Rapier playground",
  handler: () => "Use physicsdemo start [seed], cubes [count], or stop",
  subcommands: [
    {
      name: "start",
      description: "Spawn the floor, bean, orbit camera, cubes and hinged gate",
      args: [{ name: "seed", type: "int" }],
      handler: ({ seed }) => start(typeof seed === "number" ? seed : undefined),
    },
    {
      name: "stop",
      description: "Remove the playground and restore the previous camera",
      handler: stop,
    },
    {
      name: "cubes",
      description: "Drop more cubes into the active playground",
      args: [{ name: "count", type: "int" }],
      handler: ({ count }) => {
        if (!scene || starting) return "Start the playground first: physicsdemo start";
        const amount = typeof count === "number" ? count : 12;
        if (amount < 1 || amount > 200) return "Count must be between 1 and 200.";
        spawnCubes(scene, amount);
        return `Dropped ${amount} cubes.`;
      },
    },
  ],
});
Engine.on("tick", () => {
  if (!scene || starting) return;
  const [lookX, lookY] = controls.orbit.value;
  yaw -= Input.mouseDelta[0] * 0.002 + lookX * 2.4 * Time.deltaSeconds;
  pitch = Math.max(
    -1.1,
    Math.min(-0.08, pitch - Input.mouseDelta[1] * 0.002 + lookY * 1.6 * Time.deltaSeconds),
  );
  const [strafe, forward] = controls.move.value;
  const x = -Math.sin(yaw) * forward + Math.cos(yaw) * strafe;
  const z = -Math.cos(yaw) * forward - Math.sin(yaw) * strafe;
  const length = Math.hypot(x, z);
  if (length > 0) {
    scene.model.setComponent(
      new BuiltInComponents.Transform().setEulerRadians(0, Math.atan2(-x, -z), 0),
    );
  }
  const speed = controls.sprint.value ? 7 : 4;
  Physics.body(scene.player).setLinearVelocity([x * speed, 0, z * speed], { axes: ["x", "z"] });
  if (controls.reset.wasPressed)
    Physics.body(scene.player)
      .teleport([0, 1.1, 6])
      .setLinearVelocity([0, 0, 0])
      .setAngularVelocity([0, 0, 0]);
  updateCamera();
});
Engine.on("init", () => {
  const initial = Scene.initialScene();
  if (
    initial &&
    initial.path.replace("://scenes/", "://").replace(/\.wscene$/, "") === "core://playground"
  ) {
    void start()
      .then((message) => Engine.log("info", message))
      .catch((error) => Engine.log("error", String(error)));
  } else {
    Engine.log(
      "info",
      "Physics playground available: physicsdemo start (F2 console). Nothing spawns until activated.",
    );
  }
});
