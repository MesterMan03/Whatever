import { Input } from "@whatever-engine/api";

export const controls = Input.defineActions({
  move: Input.vector2(
    Input.keys2D({ up: "KeyW", down: "KeyS", left: "KeyA", right: "KeyD" }),
    Input.keys2D({ up: "ArrowUp", down: "ArrowDown", left: "ArrowLeft", right: "ArrowRight" }),
    Input.stick("left"),
  ),
  look: Input.vector2(Input.stick("right")),
  sprint: Input.button(
    Input.key("ShiftLeft"),
    Input.key("ShiftRight"),
    Input.padButton("leftThumb"),
  ),
  fire: Input.button(Input.mouseButton("Left"), Input.triggerButton("right", 0.25)),
  confirm: Input.button(Input.mouseButton("Left")),
  restart: Input.button(Input.key("KeyR"), Input.padButton("north")),
});
