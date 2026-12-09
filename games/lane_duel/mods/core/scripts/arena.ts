import { BuiltInComponents as B, Engine, Scene } from "@whatever-engine/api";
import type { Pilot } from "./protocol.ts";

const shader = "core://sprite.wgsl";
const tags = ["cyan", "amber"];
export const colors = ["CYAN", "AMBER"];
const laneX = (lane: number) => (lane - 2) * 2;

function sprite(texture: string, x: number, y: number, z: number, w: number, h: number) {
  return Scene.createEntity()
    .setComponent(new B.Transform({ position: [x, y, z], scale: [w, 1, h] }))
    .setComponent(new B.SpriteRenderer({ texture: `core://${texture}.png`, shader }));
}

function label(z: number, font_size: number, text: string) {
  return Scene.createEntity()
    .setComponent(new B.Transform({ position: [0, 0.12, z] }))
    .setComponent(new B.TextRenderer({ text, shader, font: "core://default.ttf", font_size }));
}

export function createArena() {
  const camera = Scene.createEntity()
    .setComponent(new B.Transform({ position: [0, 15, 0] }).setEulerRadians(-Math.PI / 2, 0, 0))
    .setComponent(new B.Camera());
  Engine.setMainCamera(camera);
  sprite("backdrop", 0, -0.5, 0, 100, 100);
  sprite("arena", 0, 0, 0, 10, 6);
  const ships = tags.map((tag, i) =>
    sprite(tag, 0, 0.08, i === 0 ? 2.3 : -2.3, 1, 1).setEnabled(false),
  );
  const beams = tags.map((tag) => sprite(tag + "-beam", 0, 0.04, 0, 0.13, 4.6).setEnabled(false));
  const ttl = [0, 0];
  const board = label(-4.3, 36, "LANE DUEL");
  const status = label(3.75, 24, "Joining server…");
  label(4.5, 20, "A / D or D-pad    •    Space or RT to fire");
  return {
    status(text: string) {
      status.editComponent("core:text_renderer", (c) => {
        c.text = text;
      });
    },
    state(pilots: Pilot[]) {
      pilots.forEach((p, i) => {
        ships[i].setEnabled(p.online);
        ships[i].editComponent("core:transform", (c) => {
          c.position[0] = laneX(p.lane);
        });
      });
      board.editComponent("core:text_renderer", (c) => {
        c.text = `CYAN   ${pilots[0].score}     /     ${pilots[1].score}   AMBER`;
      });
    },
    clear() {
      for (const ship of ships) ship.setEnabled(false);
      for (const beam of beams) beam.setEnabled(false);
      board.editComponent("core:text_renderer", (c) => {
        c.text = "LANE DUEL";
      });
    },
    beam(seat: number, lane: number) {
      beams[seat].editComponent("core:transform", (c) => {
        c.position[0] = laneX(lane);
      });
      beams[seat].setEnabled(true);
      ttl[seat] = 0.18;
    },
    tick(dt: number) {
      ttl.forEach((time, i) => {
        if (time <= 0) return;
        ttl[i] = time - dt;
        if (ttl[i] <= 0) beams[i].setEnabled(false);
      });
    },
  };
}
