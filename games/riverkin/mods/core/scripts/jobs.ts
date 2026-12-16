import { Orchestra } from "@whatever-engine/api";
import { plan, type Snapshot } from "./brain.ts";

// Keep engine and scene imports out of the computation module. Pack each
// contiguous group of paths together to avoid a wire tag on every cell.
export const decide = Orchestra.compose((data: string, index: number, count: number) => {
  return JSON.stringify(plan(JSON.parse(data) as Snapshot, index, count));
});
