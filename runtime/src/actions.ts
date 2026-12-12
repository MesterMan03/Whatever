import {
  Input,
  previousKeys,
  previousMouseButtons,
  type MouseButtonCode,
  type KeyCode,
} from "./input.ts";
import {
  lastDevice,
  lastPadId,
  pads,
  previousPads,
  type PadButton,
  type Vec2,
} from "./controllers.ts";

type KeyBinding = { kind: "key"; code: KeyCode };
type PadBinding = { kind: "pad"; button: PadButton };
type MouseBinding = { kind: "mouse"; button: MouseButtonCode };
type Threshold = { kind: "threshold"; side: "left" | "right"; threshold: number };
type Digital = KeyBinding | PadBinding | MouseBinding | Threshold;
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
  ? {
      readonly wasPressed: boolean;
      readonly wasReleased: boolean;
      readonly becameDown: boolean;
      readonly becameUp: boolean;
    }
  : {});
export const actionBindings = {
  key: (code: KeyCode): KeyBinding => ({ kind: "key", code }),
  mouseButton: (button: MouseButtonCode): MouseBinding => ({ kind: "mouse", button }),
  triggerButton: (side: "left" | "right", threshold = 0.5): Threshold => {
    if (!Number.isFinite(threshold) || threshold <= 0 || threshold > 1)
      throw new RangeError("Expected a trigger threshold in (0, 1]");
    return { kind: "threshold", side, threshold };
  },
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
    const devices = (source = pads) =>
      options.gamepadId === undefined ? source : source.filter((p) => p.id === options.gamepadId);
    function digital(b: Digital, mode: "value" | "pressed" | "released" | "prior"): boolean {
      if (b.kind === "mouse") {
        if (mode === "prior") return previousMouseButtons.includes(b.button);
        if (mode === "value") return Input.isMouseButtonDown(b.button);
        return mode === "pressed"
          ? Input.wasMouseButtonPressed(b.button)
          : Input.wasMouseButtonReleased(b.button);
      }
      if (b.kind === "threshold") {
        const held = (source: typeof pads) =>
          devices(source).some(
            (p) => (b.side === "left" ? p.leftTrigger : p.rightTrigger) >= b.threshold,
          );
        if (mode === "prior") return held(previousPads);
        if (mode === "value") return held(pads);
        return mode === "pressed"
          ? held(pads) && !held(previousPads)
          : held(previousPads) && !held(pads);
      }
      if (mode === "prior")
        return b.kind === "key"
          ? previousKeys.isPressed(b.code)
          : devices(previousPads).some((p) => p.isDown(b.button));
      if (b.kind === "key")
        return mode === "value"
          ? Input.isKeyDown(b.code)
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
          x = Number(Input.isKeyDown(d.right)) - Number(Input.isKeyDown(d.left)),
          y = Number(Input.isKeyDown(d.up)) - Number(Input.isKeyDown(d.down));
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
      if (b.kind === "mouse") return { device: "keyboard", label: b.button + " mouse button" };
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
          get becameDown() {
            return (
              definition.kind === "button" &&
              this.value &&
              !(bindings as Digital[]).some((b) => digital(b, "prior"))
            );
          },
          get becameUp() {
            return (
              definition.kind === "button" &&
              !this.value &&
              (bindings as Digital[]).some((b) => digital(b, "prior"))
            );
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
