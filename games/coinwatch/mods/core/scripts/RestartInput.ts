import type { RunSession } from "./RunSession.ts";
import { Component, Input } from "@whatever-engine/api";
import { emit, run } from "./session.ts";
import { controls } from "./controls.ts";
export class RestartInput extends Component {
  static readonly type = "core:RestartInput";
  session: RunSession | null = null;
  override tick(): void {
    if (
      controls.restart.wasPressed ||
      (run(this.session)?.over && Input.wasMouseButtonPressed("Left"))
    )
      emit(this.session, { type: "restart" });
  }
}
