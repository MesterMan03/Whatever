import { BuiltInComponents as C, Engine, Physics, type Entity } from "@whatever-engine/api";

type XYZ = [number, number, number];
type Factory = () => Entity;
const tau = 2 * Math.PI;
const gold = "markbench://shaders/alloy.wgsl";
const glass = "markbench://shaders/pearl.wgsl";

export function scenes(create: Factory, quick: boolean) {
  const segments = quick ? 32 : 96;
  const balls = quick ? 48 : 480;
  const jewels: { entity: Entity; x: number; z: number }[] = [];
  const rotors: Entity[] = [];
  const marbles: Entity[] = [];
  let camera: Entity;
  function pose(position: XYZ, scale: XYZ = [1, 1, 1]) {
    return create().setComponent(new C.Transform({ position, scale }));
  }
  function mesh(position: XYZ, scale: XYZ, shader = gold, shape = "cube") {
    return pose(position, scale).setComponent(
      new C.MeshRenderer({
        mesh: "core://meshes/" + shape + ".obj",
        shader,
      }),
    );
  }
  function pearl(position: XYZ, radius: number, shader = glass) {
    return mesh(position, [radius, radius, radius], shader, "sphere");
  }
  function sky() {
    mesh([0, 0, -80], [1600, 1200, 1], "markbench://shaders/sky.wgsl");
    camera = pose([0, 4, 22]).setComponent(new C.Camera({ fovy_degrees: 44, zfar: 1200 }));
    Engine.setMainCamera(camera);
    create().setComponent(new C.AmbientLight({ color: [0.18, 0.28, 0.54], intensity: 0.6 }));
    create().setComponent(
      new C.DirectionalLight({ direction: [-1, 2, 1], color: [1, 0.82, 0.6], intensity: 1.6 }),
    );
  }
  function orbit(angle: number, radius: number, height: number) {
    camera.setComponent(
      new C.Transform({
        position: [radius * Math.sin(angle), height, radius * Math.cos(angle)],
      }).setEulerRadians(-Math.atan2(height, radius), angle, 0),
    );
  }
  function light(parent: Entity, position: XYZ, color: XYZ) {
    pose(position)
      .setParent(parent)
      .setComponent(new C.PointLight({ color, intensity: 1.75, range: 10 }));
  }
  return [
    {
      id: "orrery",
      count: segments * 6,
      draws: 2 + 6 * (segments + segments / 4 + 1),
      graphics: true,
      setup() {
        sky();
        pearl([0, 0, 0], 2.1, "markbench://shaders/sun.wgsl");
        for (let band = 0; band < 6; band++) {
          const rotor = pose([0, 0, 0]);
          rotors.push(rotor);
          const radius = 3.2 + band * 1.04;
          const arc = (radius * tau) / segments;
          // Nested raceways. Tangential links alternate between rails and radial teeth.
          for (let i = 0; i < segments; i++) {
            const a = (i * tau) / segments;
            const key = i % 8 === 0;
            const xyz: XYZ = [radius * Math.sin(a), 0, radius * Math.cos(a)];
            mesh(xyz, [arc * 0.94, key ? 0.24 : 0.095, key ? 0.48 : 0.16], key ? glass : gold)
              .setParent(rotor)
              .setEulerDegrees(0, (i * 360) / segments, 0);
            if (i % 4 === 0) {
              const jewel = pearl(
                [xyz[0], 0.19, xyz[2]],
                key ? 0.18 : 0.09,
                key ? glass : gold,
              ).setParent(rotor);
              jewels.push({ entity: jewel, x: xyz[0], z: xyz[2] });
            }
          }
          pearl(
            [0, 0.12, radius],
            0.37 + 0.07 * band,
            band % 2 ? glass : "core://shaders/mesh_lit.wgsl",
          ).setParent(rotor);
          light(rotor, [0, 0.8, radius], band % 2 ? [0.1, 0.8, 1] : [1, 0.35, 0.06]);
        }
      },
      step(tick: number) {
        const t = tick / 60;
        for (const [i, rotor] of rotors.entries()) {
          const sign = i % 2 ? 1 : -1;
          rotor.setEulerDegrees(
            12 + 7 * i + 12 * Math.sin(t + i),
            (i * 61 + t * (34 - i * 3)) * sign,
            sign * (18 + i * 5),
          );
        }
        for (const [i, jewel] of jewels.entries()) {
          jewel.entity.move([jewel.x, 0.42 + 0.23 * Math.sin(t * 4 + i * 0.8), jewel.z]);
        }
        orbit(0.42 * Math.sin(t * 0.8), 26 - 1.6 * Math.sin(t * 0.64), 5 + 3 * Math.sin(t));
      },
    },
    {
      id: "cascade",
      count: balls,
      draws: balls + 146,
      graphics: true,
      setup() {
        sky();
        const world = create().setComponent(
          new Physics.World({ substeps: 4, gravity: [0, -18, 0] }),
        );
        function wall(position: XYZ, size: XYZ, visible = true) {
          (visible ? mesh(position, size) : pose(position))
            .setComponent(Physics.RigidBody.fixed({ world }))
            .setComponent(
              new Physics.Collider({ shape: Physics.Shape.box({ size }), restitution: 0.68 }),
            );
        }
        wall([0, 7, 0], [20, 0.2, 8], false);
        wall([0, -4.5, 0], [20, 0.5, 8]);
        for (const side of [-1, 1]) {
          mesh([side * 9.85, 0, 0], [0.3, 9, 8]);
          wall([side * 9.85, 1, 0], [0.3, 12, 8], false);
          wall([0, 0, side * 4.1], [20, 14, 0.2], false);
          for (let i = 0; i < 40; i++)
            mesh([i * 0.49 - 9.55, -4.12, side * 3.86], [0.38, 0.16, 0.22], glass);
        }
        for (let row = 0; row < 3; row++) {
          for (let i = 0; i < 9; i++) {
            const x = 2.1 * (i - 4) + (row % 2 ? 0.52 : -0.52);
            const y = row * 1.55 - 2.7;
            wall([x, y, 0], [0.32, 0.32, 7.8]);
            pearl([x, y, 3.91], 0.21, glass);
          }
        }
        for (let i = 0; i < 8; i++) {
          const strut = mesh([(i - 3.5) * 2.65, 0, -4.4], [0.13, 11, 0.2]);
          light(strut, [0, 0, 12], i % 2 ? [0.9, 0.22, 0.06] : [0.04, 0.54, 1]);
        }
        for (let i = 0; i < balls; i++) {
          const position: XYZ = [
            (((i * 7) % 20) - 9.5) * 0.89,
            1.4 + Math.floor(i / 120) * 0.92 + 0.075 * Math.sin(i),
            ((Math.floor(i / 20) % 6) - 2.5) * 1.13,
          ];
          marbles.push(
            pearl(position, 0.365, [glass, gold, "core://shaders/mesh_lit.wgsl"][i % 3])
              .setComponent(Physics.RigidBody.dynamic({ world, canSleep: false }))
              .setComponent(
                new Physics.Collider({
                  shape: Physics.Shape.sphere(0.365),
                  friction: 0.14,
                  restitution: 0.78,
                }),
              ),
          );
        }
      },
      step(tick: number) {
        // Stagger the launches so contacts continue throughout the measurement.
        for (let i = tick % 60; i < balls; i += 60) {
          Physics.body(marbles[i]!).setLinearVelocity([
            3 * Math.cos(i),
            12 + 2 * Math.sin(i),
            3 * Math.sin(i),
          ]);
        }
        orbit(
          0.36 * Math.cos(tick / 65),
          20 + 2 * Math.cos(tick / 52),
          8 + 3 * Math.sin(tick / 70),
        );
      },
    },
  ];
}
