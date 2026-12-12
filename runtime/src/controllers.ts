export type PadButton =
  | "south"
  | "east"
  | "west"
  | "north"
  | "leftBumper"
  | "rightBumper"
  | "leftTrigger"
  | "rightTrigger"
  | "leftThumb"
  | "rightThumb"
  | "select"
  | "start"
  | "dpadUp"
  | "dpadDown"
  | "dpadLeft"
  | "dpadRight";
export type Vec2 = readonly [number, number];
type PadData = {
  xbox?: boolean;
  id: string;
  down: PadButton[];
  pressed: PadButton[];
  released: PadButton[];
  leftStick: Vec2;
  rightStick: Vec2;
  leftTrigger: number;
  rightTrigger: number;
};
export type ControllerFrame = {
  pads: Record<string, PadData>;
  connected: string[];
  disconnected: string[];
  keysDown: string[];
  keysUp: string[];
};
export interface GamepadSnapshot {
  readonly layout: "xbox" | "generic";
  readonly id: string;
  readonly leftStick: Vec2;
  readonly rightStick: Vec2;
  readonly leftTrigger: number;
  readonly rightTrigger: number;
  isDown(button: PadButton): boolean;
  wasPressed(button: PadButton): boolean;
  wasReleased(button: PadButton): boolean;
}
const pair = (v: Vec2): Vec2 => Object.freeze([v[0], v[1]] as const);
export let pads: readonly GamepadSnapshot[] = Object.freeze([]);
export let previousPads: readonly GamepadSnapshot[] = [];
export let connected: readonly string[] = Object.freeze([]);
export let disconnected: readonly string[] = Object.freeze([]);
export let keyDown: ReadonlySet<string> = new Set(),
  keyUp: ReadonlySet<string> = new Set();
export let lastPadId: string | undefined;
export let lastDevice: "keyboard" | "gamepad" = "keyboard";
export function refresh(frame: ControllerFrame | undefined, desktopActivity: boolean): void {
  const prior = pads;
  previousPads = prior;
  keyDown = new Set(frame?.keysDown);
  keyUp = new Set(frame?.keysUp);
  connected = Object.freeze([...(frame?.connected ?? [])]);
  disconnected = Object.freeze([...(frame?.disconnected ?? [])]);
  let padActivity = false;
  pads = Object.freeze(
    Object.values(frame?.pads ?? {}).map((p) => {
      const old = prior.find((x) => x.id === p.id);
      const moved = (raw: Vec2, prev?: Vec2) =>
        Math.hypot(...raw) > 0.25 &&
        Math.hypot(raw[0] - (prev?.[0] ?? 0), raw[1] - (prev?.[1] ?? 0)) > 0.04;
      const active =
        p.pressed.length > 0 ||
        moved(p.leftStick, old?.leftStick) ||
        moved(p.rightStick, old?.rightStick) ||
        (p.leftTrigger > 0.15 && p.leftTrigger - (old?.leftTrigger ?? 0) > 0.04) ||
        (p.rightTrigger > 0.15 && p.rightTrigger - (old?.rightTrigger ?? 0) > 0.04);
      if (active) {
        padActivity = true;
        lastPadId = p.id;
      }
      const down = new Set(p.down),
        pressed = new Set(p.pressed),
        released = new Set(p.released);
      return Object.freeze({
        id: p.id,
        layout: p.xbox ? ("xbox" as const) : ("generic" as const),
        leftStick: pair(p.leftStick),
        rightStick: pair(p.rightStick),
        leftTrigger: p.leftTrigger,
        rightTrigger: p.rightTrigger,
        isDown: (b: PadButton) => down.has(b),
        wasPressed: (b: PadButton) => pressed.has(b),
        wasReleased: (b: PadButton) => released.has(b),
      });
    }),
  );
  if (desktopActivity || keyDown.size > 0 || !pads.length) lastDevice = "keyboard";
  else if (padActivity) lastDevice = "gamepad";
}
