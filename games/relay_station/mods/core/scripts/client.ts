import settings, { station } from "./settings.cjs";
import {
  Engine,
  Scene,
  Window,
  BuiltInComponents as B,
  Skeleton,
  AnimationController,
  PoseMath,
} from "@whatever-engine/api";
const rig = new Skeleton([
  { name: "shoulder", position: [-3.13, 0.97, 0] },
  { name: "elbow", parent: "shoulder", position: [2.24, 0, 0] },
  { name: "wrist", parent: "elbow", position: [2.43, 0, 0] },
  { name: "display", position: [3.18, 2.25, -0.58] },
]);
const cycle = new AnimationController(rig, {
  transfer: {
    duration: settings.duration,
    loop: true,
    tracks: {
      display: [
        [0, -29],
        [3, -29],
        [8, 6],
        [10, 6],
        [14, -12],
        [17, -29],
      ].map(([time, y]) => ({ time, rotation: PoseMath.euler(-7, y, 0) })),
    },
  },
}).play("transfer");
function mesh(name, p = [0, 0, 0]) {
  return Scene.spawnMesh(
    "core://" + name + ".glb",
    name == "screen" ? "core://screen.wgsl" : "core://lit.wgsl",
    p,
  );
}
let tick;
Engine.on("init", () => {
  Window.setSize(1440, 810);
  Engine.setFpsCap(60);
  Engine.setTickRate(60);
  const cam = Scene.createEntity()
    .setComponent(new B.Transform())
    .setComponent(new B.Camera({ fovyDegrees: 35, msaa: 4 }));
  Engine.setMainCamera(cam);
  mesh("bay");
  const arm = ["upper", "lower", "hand"].map((n) => mesh(n)),
    claws = [-1, 1].map((f) => mesh("finger").setParent(arm[2]));
  const cell = mesh("cell"),
    monitor = mesh("bezel"),
    panel = mesh("screen").setParent(monitor);
  const pale = [0.82, 0.94, 1, 1],
    mint = [0.1, 0.94, 0.87, 1],
    dim = [0.37, 0.56, 0.71, 1],
    gold = [1, 0.56, 0.12, 1];
  panel.setComponent(
    new B.ScreenPanel({ size: [600, 400], surfaceScale: 2, background: [0.004, 0.016, 0.034, 1] }),
  );
  function box(x, y, w, h, background) {
    return Scene.addScreenPanel({ offset: [x, y], size: [w, h], background, padding: 0 })
      .setParent(panel)
      .getComponent(B.ScreenPanel);
  }
  function label(x, y, w, h, text, fontSize, color, align = "left", mono = false) {
    return Scene.addScreenPanel({
      offset: [x, y],
      size: [w, h],
      padding: 0,
      text,
      fontSize,
      color,
      align,
      monospace: mono,
    })
      .setParent(panel)
      .getComponent(B.ScreenPanel);
  }
  box(38, 42, 16, 24, mint);
  label(73, 32, 390, 50, station, 32, mint, "left", true);
  label(418, 32, 144, 50, "A > B", 32, pale, "right", true);
  box(38, 93, 524, 2, [0.08, 0.18, 0.23, 1]);
  const state = label(34, 112, 538, 108, "Standby", 76, pale);
  const detail = label(38, 244, 340, 56, "CELL TRANSFER", 30, dim, "left", true),
    percent = label(362, 235, 200, 60, "0%", 40, gold, "right", true);
  box(38, 309, 524, 26, [0.03, 0.095, 0.15, 1]);
  const bar = box(38, 309, 1, 26, gold);
  for (let i = 1; i < 20; i++) box(38 + 26.2 * i, 308, 4, 28, [0.004, 0.016, 0.034, 1]);
  Scene.addScreenPanel({
    offset: [20, 17],
    size: [393, 45],
    background: [0.004, 0.016, 0.034, 0.94],
  });
  Scene.addScreenPanel({ offset: [32, 28], size: [5, 23], background: mint });
  Scene.addScreenPanel({
    offset: [50, 25],
    size: [560, 48],
    padding: 0,
    text: "WHATEVER ENGINE   /   0.13.2",
    monospace: true,
    fontSize: 21,
    color: pale,
  });
  Scene.addAmbientLight([0.55, 0.69, 0.97], 0.42);
  Scene.addDirectionalLight([0.42, 0.84, 0.38], [1, 0.94, 0.89], 1.05);
  Scene.addPointLight([-3, 4, 2.1], [1, 0.62, 0.34], 2.7, 5.4);
  Scene.addPointLight([3, 3, 1], [0.28, 0.6, 1], 2, 5);
  const glow = Scene.addPointLight([0, 1, 0], [0.03, 0.92, 1], 4, 2.65);
  const lights = [];
  for (let i = 0; i < 9; i++) {
    const x = (i - 4) * 1.6;
    lights.push([
      mesh("strip", [x, 3.98, -4.59]).setEnabled(false),
      Scene.addPointLight([x, 3.8, -3.96], [0.07, 0.82, 1], 0, 3.8).getComponent(B.PointLight),
    ]);
  }
  const smooth = (t, a, b) => {
    let r = Math.min(1, Math.max(0, (t - a) / (b - a)));
    return r * r * (3 - 2 * r);
  };
  const move = (e, position, rotation = [0, 0, 0, 1]) =>
    e.setComponent(new B.Transform({ position, rotation }));
  let time = 0,
    prev = "",
    last = -1,
    count = -1;
  tick = (dt) => {
    time += dt;
    cycle.update(dt);
    let t = time % settings.duration;
    let lower = smooth(t, 1, 2.6),
      lift = smooth(t, 3.2, 5.4),
      reach = smooth(t, 5.0, 8.35),
      dock = smooth(t, 8.05, 9.95),
      retreat = smooth(t, 10.6, 13.2);
    let x = -1.36 + 2.24 * reach,
      y = 0.77 + 1.24 * (lift - dock);
    let wrist = [
      x - 1.42 * retreat,
      y + 0.69 + 0.92 * (1 - lower) + 0.9 * smooth(t, 10.55, 11.9),
      0,
    ];
    rig.twoBone(cycle.pose, "wrist", {
      target: wrist,
      pole: [-4.3, 5, 0],
      orientation: [0, 0, 0, 1],
    });
    for (let i = 0; i < 3; i++) {
      const j = rig.socket(cycle.pose, ["shoulder", "elbow", "wrist"][i]);
      move(arm[i], j.position, j.rotation);
    }
    let grip = smooth(t, 2.6, 3.1) - smooth(t, 10, 10.5);
    for (let i = 0; i < 2; i++) move(claws[i], [(2 * i - 1) * (0.49 - 0.094 * grip), 0, 0]);
    move(cell, [x, y, 0]);
    move(glow, [x, y, 0.32]);
    const m = rig.socket(cycle.pose, "display");
    move(monitor, m.position, m.rotation);
    let yaw = -0.078 + 0.16 * smooth(t, 1, 13),
      radius = 9.95 - 0.64 * smooth(t, 1, 8) + 0.68 * smooth(t, 10, 14);
    move(
      cam,
      [Math.sin(yaw) * radius, 3.55, Math.cos(yaw) * radius],
      PoseMath.euler(-11, (yaw * 180) / Math.PI, 0),
    );
    let progress = Math.round(
      100 *
        (0.14 * lower + 0.18 * lift + 0.34 * reach + 0.12 * dock + 0.22 * smooth(t, 10.1, 13.3)),
    );
    const text =
      t < 1
        ? "Standby"
        : t < 3.2
          ? "Gripping"
          : t < 5.2
            ? "Lifting"
            : t < 8.15
              ? "In transit"
              : t < 10.1
                ? "Docking"
                : progress < 100
                  ? "Powering up"
                  : settings.active;
    if (prev != text) {
      state.text = text;
      state.color = progress == 100 ? mint : pale;
      detail.text = progress == 100 ? "RELAY ACTIVE" : "CELL TRANSFER";
      bar.background = percent.color = progress == 100 ? mint : gold;
      prev = text;
    }
    if (last != progress) {
      percent.text = progress + "%";
      bar.size = [Math.max(0.01, 5.24 * progress), 26];
      last = progress;
    }
    let num = Math.min(9, Math.max(0, Math.floor((t - 10) * 3)));
    if (num != count) {
      lights.forEach(([s, l], i) => {
        s.setEnabled(i < num);
        l.intensity = i < num ? 3 : 0;
      });
      count = num;
    }
  };
  tick(0);
});
Engine.on("tick", ({ deltaSeconds }) => {
  if (tick) tick(deltaSeconds);
});
