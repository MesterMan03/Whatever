import { Input } from "@whatever-engine/api";

export const pad = Input.defineActions({
  move: Input.vector2(Input.stick("left")),
  look: Input.vector2(Input.stick("right")),
  sprint: Input.button(Input.padButton("leftThumb")),
  fire: Input.axis(Input.trigger("right")),
  restart: Input.button(Input.padButton("north")),
});
