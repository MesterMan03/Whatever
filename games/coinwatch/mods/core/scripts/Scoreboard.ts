import type { RunSession } from "./RunSession.ts";
import { controls } from "./controls.ts";
import { Component } from "@whatever-engine/api";
import { run } from "./session.ts";
import { weaponName } from "./ProjectileWeapon.ts";
export class Scoreboard extends Component {
  static readonly type = "core:Scoreboard";
  session: RunSession | null = null;
  private lastText = "";
  override tick(): void {
    const state = run(this.session);
    if (!state) return;
    const restart = controls.restart.prompt();
    const controller = restart?.device === "gamepad";
    const text = state.over
      ? `GAME OVER\nSCORE  ${state.score}\n${state.coins} coins  /  ${state.kills} sentinels\n${controller ? restart.label : "CLICK / R"} to try again`
      : `COINWATCH\nSCORE  ${state.score}\nCOINS ${state.coins}   KILLS ${state.kills}\nSURVIVED ${Math.floor(state.elapsed)}s\n${controller ? `${controls.fire.prompt()?.label} FIRE / ${controls.sprint.prompt()?.label} SPRINT` : "WASD / SHIFT / LEFT CLICK"}\n${weaponName()}`;
    if (text === this.lastText) return;
    this.lastText = text;
    this.entity.editComponent("core:text_renderer", (c) => {
      c.text = text;
      c.color = state.over ? [1, 0.35, 0.3, 1] : [1, 0.91, 0.55, 1];
    });
  }
}
