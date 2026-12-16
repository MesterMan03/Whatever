import type { TouchPoint } from "./input.ts";
type Point = readonly [number, number];
export type Gesture =
  | {
      readonly kind: "tap" | "doubleTap" | "longPress";
      readonly id: number;
      readonly position: Point;
    }
  | {
      readonly kind: "drag" | "swipe";
      readonly id: number;
      readonly position: Point;
      readonly delta: Point;
    }
  | {
      readonly kind: "transform";
      readonly ids: readonly [number, number];
      readonly center: Point;
      readonly scale: number;
      readonly rotation: number;
    };

type Finger = {
  origin: Point;
  position: Point;
  age: number;
  moved: boolean;
  held: boolean;
  shared: boolean;
};
const distance = (a: Point, b: Point) => Math.hypot(a[0] - b[0], a[1] - b[1]);

/** Optional per-surface recognizer. Feed one tick of contacts at a time.
 * Call reset when a different screen takes ownership of input. */
export class GestureTracker {
  private contacts = new Map<number, Finger>();
  private lastTap?: Point;
  private sinceTap = 0;
  reset() {
    this.contacts.clear();
    this.sinceTap = 0;
    this.lastTap = undefined;
  }
  update(samples: readonly TouchPoint[], seconds: number): readonly Gesture[] {
    const out: Gesture[] = [];
    if (!samples.length) this.contacts.clear();
    const dt = Number.isFinite(seconds) ? Math.max(0, seconds) : 0;
    this.sinceTap += dt;
    if (this.sinceTap > 0.32) this.lastTap = undefined;
    const before = this.pair();
    for (const finger of this.contacts.values()) finger.age += dt;
    let changed = false;
    for (const { id, phase, position, delta } of samples) {
      if (phase === "began") {
        changed = true;
        const shared = this.contacts.size > 0;
        if (shared) {
          this.lastTap = undefined;
          for (const finger of this.contacts.values()) finger.shared = true;
        }
        this.contacts.set(id, {
          origin: position,
          position,
          age: 0,
          moved: false,
          held: false,
          shared,
        });
        continue;
      }
      const finger = this.contacts.get(id);
      if (!finger) continue;
      if (phase === "ended" || phase === "cancelled") {
        this.contacts.delete(id);
        changed = true;
      }
      if (phase === "cancelled" || finger.shared) {
        this.lastTap = undefined;
        finger.position = position;
        continue;
      }
      finger.position = position;
      const travel = distance(position, finger.origin);
      finger.moved ||= travel > 12;
      if (finger.moved) this.lastTap = undefined;
      if (finger.moved && (delta[0] || delta[1])) out.push({ kind: "drag", id, position, delta });
      if (phase === "ended") {
        if (!finger.moved && !finger.held && finger.age < 0.45) {
          const twice = this.lastTap && distance(position, this.lastTap) <= 32;
          out.push({ kind: twice ? "doubleTap" : "tap", id, position });
          this.lastTap = twice ? undefined : position;
          this.sinceTap = 0;
        } else if (travel >= 80 && finger.age <= 0.4) {
          out.push({
            kind: "swipe",
            id,
            position,
            delta: [position[0] - finger.origin[0], position[1] - finger.origin[1]],
          });
        }
      } else if (!finger.moved && !finger.held && finger.age >= 0.45) {
        finger.held = true;
        out.push({ kind: "longPress", id, position });
      }
    }
    const after = this.pair();
    if (!changed && before && after && before.length > 0 && after.length > 0) {
      const turn = after.angle - before.angle;
      const rotation = Math.atan2(Math.sin(turn), Math.cos(turn));
      const scale = after.length / before.length;
      if (rotation || scale !== 1 || distance(before.center, after.center))
        out.push({ kind: "transform", ids: after.ids, center: after.center, rotation, scale });
    }
    return out;
  }
  private pair() {
    if (this.contacts.size !== 2) return;
    const entries = this.contacts.entries();
    const [first, { position: a }] = entries.next().value!;
    const [second, { position: b }] = entries.next().value!;
    return {
      ids: [first, second] as const,
      center: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2] as const,
      length: distance(a, b),
      angle: Math.atan2(b[1] - a[1], b[0] - a[0]),
    };
  }
}
