import { Input, type KeyCode } from "./input.ts";
import { lastDevice, lastPadId, pads, type PadButton, type Vec2 } from "./controllers.ts";

type KeyBinding = { kind: "key"; code: KeyCode };
type PadBinding = { kind: "pad"; button: PadButton };
type Digital = KeyBinding | PadBinding;
type Directions = { up: KeyCode; down: KeyCode; left: KeyCode; right: KeyCode };
type Vector =
  | { kind: "keys"; directions: Directions }
  | { kind: "stick"; side: "left" | "right"; deadzone: number };
type Scalar = Digital | { kind: "trigger"; side: "left" | "right" };
type Definition =
  | { kind: "button"; bindings: readonly Digital[] }
  | { kind: "vector2"; bindings: readonly Vector[] }
  | { kind: "axis"; bindings: readonly Scalar[] };
type Binding = Digital | Vector | Scalar;
export type BindingPrompt = { device: "keyboard" | "gamepad"; label: string; glyph?: string };
type Action<D extends Definition> = {
  readonly value: D["kind"] extends "vector2"
    ? Vec2
    : D["kind"] extends "button"
      ? boolean
      : number;
  rebind(...bindings: D["bindings"]): void;
  prompt(): BindingPrompt | null;
} & (D["kind"] extends "button"
  ? { readonly wasPressed: boolean; readonly wasReleased: boolean }
  : {});
export const actionBindings = {
  key: (code: KeyCode): KeyBinding => ({ kind: "key", code }),
  padButton: (button: PadButton): PadBinding => ({ kind: "pad", button }),
  keys2D: (directions: Directions): Vector => ({ kind: "keys", directions }),
  stick: (side: "left" | "right", options: { deadzone?: number } = {}): Vector => {
    const deadzone = options.deadzone ?? 0.15;
    if (!Number.isFinite(deadzone) || deadzone < 0 || deadzone >= 1)
      throw new RangeError("deadzone must be in [0, 1)");
    return { kind: "stick", side, deadzone };
  },
  trigger: (side: "left" | "right"): Scalar => ({ kind: "trigger", side }),
  button: (...bindings: Digital[]) => ({ kind: "button" as const, bindings }),
  vector2: (...bindings: Vector[]) => ({ kind: "vector2" as const, bindings }),
  axis: (...bindings: Scalar[]) => ({ kind: "axis" as const, bindings }),
  defineActions<const D extends Record<string, Definition>>(
    definitions: D,
    options: { gamepadId?: string } = {},
  ): { [K in keyof D]: Action<D[K]> } {
    const devices = () =>
      options.gamepadId === undefined ? pads : pads.filter((p) => p.id === options.gamepadId);
    function digital(b: Digital, mode: "value" | "pressed" | "released"): boolean {
      if (b.kind === "key")
        return mode === "value"
          ? Input.isPressed(b.code)
          : mode === "pressed"
            ? Input.wasKeyPressed(b.code)
            : Input.wasKeyReleased(b.code);
      return devices().some((p) =>
        mode === "value"
          ? p.isDown(b.button)
          : mode === "pressed"
            ? p.wasPressed(b.button)
            : p.wasReleased(b.button),
      );
    }
    function vector(b: Vector): Vec2 {
      if (b.kind === "keys") {
        const d = b.directions,
          x = Number(Input.isPressed(d.right)) - Number(Input.isPressed(d.left)),
          y = Number(Input.isPressed(d.up)) - Number(Input.isPressed(d.down));
        const n = Math.max(1, Math.hypot(x, y));
        return [x / n, y / n];
      }
      let best: Vec2 = [0, 0],
        max = 0;
      for (const p of devices()) {
        const [x, y] = b.side === "left" ? p.leftStick : p.rightStick;
        const n = Math.hypot(x, y);
        if (n <= b.deadzone || n <= max) continue;
        max = n;
        const scale = (Math.min(1, n) - b.deadzone) / ((1 - b.deadzone) * n);
        best = [x * scale, y * scale];
      }
      return best;
    }
    function prompt(b: Binding): BindingPrompt {
      if (b.kind === "key")
        return { device: "keyboard", label: b.code.replace(/^Key(?=[A-Z]$)/, "") };
      if (b.kind === "keys")
        return {
          device: "keyboard",
          label: Object.values(b.directions)
            .map((k) => k.replace(/^Key/, ""))
            .join(" / "),
        };
      const name =
        b.kind === "pad" ? b.button : b.side + (b.kind === "stick" ? "Stick" : "Trigger");
      const labels: Partial<Record<PadButton, string>> = {
        south: "A",
        east: "B",
        west: "X",
        north: "Y",
        leftBumper: "LB",
        rightBumper: "RB",
        leftTrigger: "LT",
        rightTrigger: "RT",
      };
      const xbox =
        (devices().find((p) => p.id === lastPadId) ?? devices()[0])?.layout === "xbox" &&
        b.kind === "pad"
          ? labels[b.button]
          : undefined;
      return {
        device: "gamepad",
        label: xbox ?? name.replace(/([A-Z])/g, " $1").replace(/^./, (c) => c.toUpperCase()),
        glyph: (xbox ? "xbox." : "gamepad.") + name,
      };
    }
    return Object.fromEntries(
      Object.entries(definitions).map(([name, definition]) => {
        let bindings: readonly Binding[] = [...definition.bindings];
        const action = {
          rebind(...next: Binding[]) {
            bindings = [...next];
          },
          prompt() {
            const choices = bindings.map(prompt);
            return choices.find((p) => p.device === lastDevice) ?? choices[0] ?? null;
          },
          get value() {
            if (definition.kind === "vector2")
              return (bindings as Vector[])
                .map(vector)
                .reduce<Vec2>((a, b) => (Math.hypot(...b) > Math.hypot(...a) ? b : a), [0, 0]);
            if (definition.kind === "axis")
              return (bindings as Scalar[]).reduce(
                (a, b) =>
                  Math.max(
                    a,
                    b.kind === "trigger"
                      ? devices().reduce(
                          (n, p) => Math.max(n, b.side === "left" ? p.leftTrigger : p.rightTrigger),
                          0,
                        )
                      : Number(digital(b, "value")),
                  ),
                0,
              );
            return (bindings as Digital[]).some((b) => digital(b, "value"));
          },
          get wasPressed() {
            return (
              definition.kind === "button" &&
              (bindings as Digital[]).some((b) => digital(b, "pressed"))
            );
          },
          get wasReleased() {
            return (
              definition.kind === "button" &&
              (bindings as Digital[]).some((b) => digital(b, "released"))
            );
          },
        };
        return [name, Object.freeze(action)];
      }),
    ) as unknown as { [K in keyof D]: Action<D[K]> };
  },
};
