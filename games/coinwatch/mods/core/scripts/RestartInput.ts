import type { RunSession } from "./RunSession.ts";
import { Component } from "@whatever-engine/api";
import { emit, run } from "./session.ts";
import { controls } from "./controls.ts";
export class RestartInput extends Component {
  static readonly type = "core:RestartInput";
  session: RunSession | null = null;
  override tick(): void {
    if (controls.restart.wasPressed || (run(this.session)?.over && controls.confirm.wasPressed))
      emit(this.session, { type: "restart" });
  }
}
