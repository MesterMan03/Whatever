/** Translation in model units and xyzw unit quaternions. */
export type Point3 = [number, number, number];
export type Rotation4 = [number, number, number, number];
export interface JointPose {
  position: Point3;
  rotation: Rotation4;
  scale: Point3;
}
export type AnimationPose = Record<string, JointPose>;
export interface RigJoint {
  name: string;
  parent?: string | null;
  position: Point3;
  rotation?: Rotation4;
  scale?: Point3;
}

const epsilon = 1e-7;
const origin: Point3 = [0, 0, 0];
const one: Point3 = [1, 1, 1];
const identity: Rotation4 = [0, 0, 0, 1];
const radians = Math.PI / 180;
function dot(a: Point3, b: Point3) {
  return a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
}
function cross(a: Point3, b: Point3): Point3 {
  return [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
}
function plus(a: Point3, b: Point3, w = 1): Point3 {
  return [a[0] + w * b[0], a[1] + w * b[1], a[2] + w * b[2]];
}
function minus(a: Point3, b: Point3) {
  return plus(a, b, -1);
}
function multiply(a: Point3, b: Point3): Point3 {
  return [a[0] * b[0], a[1] * b[1], a[2] * b[2]];
}
function scale(a: Point3, w: number): Point3 {
  return [w * a[0], w * a[1], w * a[2]];
}
function length(v: Point3) {
  return Math.sqrt(dot(v, v));
}
function unit(a: Point3, fallback: Point3 = origin) {
  const size = length(a);
  return size < epsilon ? fallback : scale(a, 1 / size);
}
function lerp(a: Point3, b: Point3, t: number): Point3 {
  return plus(a, minus(b, a), t);
}
function inverse(q: Rotation4): Rotation4 {
  return [-q[0], -q[1], -q[2], q[3]];
}
function normalize(q: Rotation4): Rotation4 {
  const n = Math.hypot(q[0], q[1], q[2], q[3]);
  if (n < epsilon) return [...identity];
  return [q[0] / n, q[1] / n, q[2] / n, q[3] / n];
}
function combine(left: Rotation4, right: Rotation4): Rotation4 {
  const x = left[0],
    y = left[1],
    z = left[2],
    w = left[3];
  const a = right[0],
    b = right[1],
    c = right[2],
    d = right[3];
  return [
    w * a + x * d + y * c - z * b,
    w * b + y * d + z * a - x * c,
    w * c + z * d + x * b - y * a,
    w * d - x * a - y * b - z * c,
  ];
}
function euler(x: number, y: number, z: number): Rotation4 {
  const hx = (x * radians) / 2,
    hy = (y * radians) / 2,
    hz = (z * radians) / 2;
  const a = Math.sin(hx),
    b = Math.cos(hx);
  const c = Math.sin(hy),
    d = Math.cos(hy);
  const e = Math.sin(hz),
    f = Math.cos(hz);
  return [
    a * d * f - b * c * e,
    b * c * f + a * d * e,
    b * d * e - a * c * f,
    b * d * f + a * c * e,
  ];
}
function rotate(q: Rotation4, v: Point3): Point3 {
  // v + 2 * (w * (q.xyz × v) + q.xyz × (q.xyz × v)), without scratch vectors.
  const x = q[0],
    y = q[1],
    z = q[2],
    w = 2 * q[3];
  const a = y * v[2] - z * v[1];
  const b = z * v[0] - x * v[2];
  const c = x * v[1] - y * v[0];
  return [
    v[0] + w * a + 2 * (y * c - z * b),
    v[1] + w * b + 2 * (z * a - x * c),
    v[2] + w * c + 2 * (x * b - y * a),
  ];
}
function ortho(a: Point3): Point3 {
  return unit(cross(a, Math.abs(a[0]) < 0.7 ? [1, 0, 0] : [0, 1, 0]));
}
function between(a: Point3, b: Point3): Rotation4 {
  const x = unit(a),
    y = unit(b),
    d = dot(x, y);
  if (d < epsilon - 1) return [...ortho(x), 0];
  return normalize([...cross(x, y), 1 + d]);
}
function slerp(a: Rotation4, b: Rotation4, t: number): Rotation4 {
  let d = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
  const sign = d < 0 ? -1 : 1;
  d *= sign;
  let u = 1 - t,
    v = t;
  if (t !== 0 && t !== 1 && d < 0.9995) {
    const arc = Math.acos(d),
      sin = Math.sin(arc);
    u = Math.sin(u * arc) / sin;
    v = Math.sin(v * arc) / sin;
  }
  v *= sign;
  return normalize([
    a[0] * u + b[0] * v,
    a[1] * u + b[1] * v,
    a[2] * u + b[2] * v,
    a[3] * u + b[3] * v,
  ]);
}
function compose(parent: JointPose, local: JointPose): JointPose {
  return {
    position: plus(
      parent.position,
      rotate(parent.rotation, multiply(parent.scale, local.position)),
    ),
    rotation: combine(parent.rotation, local.rotation),
    scale: multiply(parent.scale, local.scale),
  };
}
function mix(a: JointPose, b: JointPose, t: number): JointPose {
  return {
    position: lerp(a.position, b.position, t),
    rotation: slerp(a.rotation, b.rotation, t),
    scale: lerp(a.scale, b.scale, t),
  };
}
export const PoseMath = {
  dot,
  cross,
  plus,
  minus,
  multiply,
  scale,
  length,
  unit,
  lerp,
  inverse,
  normalize,
  combine,
  euler,
  rotate,
  between,
  slerp,
  compose,
  mix,
};

export interface ChainTarget {
  target: Point3;
  pole: Point3;
  weight?: number;
  /** Bend angle in degrees, with zero meaning fully extended. */
  bend?: readonly [number, number];
  /** Desired orientation of the last joint in model space. */
  orientation?: Rotation4;
}
export interface ChainResult {
  reached: boolean;
  residual: number;
  position: Point3;
}

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
const finite = (v: number[]) => v.every(Number.isFinite);

/** Reusable hierarchy. Evaluations use the supplied pose and no shared playhead. */
export class Skeleton {
  readonly joints: readonly RigJoint[];
  readonly rest: AnimationPose = Object.create(null);
  private parents: Record<string, string | null> = Object.create(null);
  constructor(joints: readonly RigJoint[]) {
    this.joints = joints.map((joint) => {
      const { name, parent, position, rotation = identity, scale = one } = joint;
      if (!name || this.rest[name] || (parent != null && !this.rest[parent]))
        throw new Error("Missing parent or duplicate joint: " + name);
      if (
        !finite(position) ||
        !finite(rotation) ||
        !finite(scale) ||
        Math.hypot(...rotation) < epsilon
      )
        throw new RangeError("Invalid bind transform: " + name);
      this.parents[name] = parent ?? null;
      this.rest[name] = {
        position: [...position],
        rotation: normalize(rotation),
        scale: [...scale],
      };
      return { ...joint };
    });
  }
  pose(source = this.rest): AnimationPose {
    const out: AnimationPose = Object.create(null);
    for (const { name } of this.joints) {
      const row = source[name] ?? this.rest[name]!;
      const p = row.position,
        q = row.rotation,
        s = row.scale;
      out[name] = {
        position: [p[0], p[1], p[2]],
        rotation: [q[0], q[1], q[2], q[3]],
        scale: [s[0], s[1], s[2]],
      };
    }
    return out;
  }
  socket(pose: AnimationPose, name: string, world?: JointPose): JointPose {
    const item = pose[name];
    if (!item || !this.rest[name]) throw new Error("No pose for joint " + name);
    const parent = this.parents[name];
    return parent
      ? compose(this.socket(pose, parent, world), item)
      : world
        ? compose(world, item)
        : item;
  }
  evaluate(pose: AnimationPose, world?: JointPose): AnimationPose {
    const result: AnimationPose = Object.create(null);
    for (const { name, parent } of this.joints) {
      const root = parent ? result[parent] : world;
      const item = pose[name] ?? this.rest[name]!;
      result[name] = root ? compose(root, item) : item;
    }
    return result;
  }
  /** Rotate a local axis toward a model-space point with an angular limit. */
  aim(
    pose: AnimationPose,
    name: string,
    localAxis: Point3,
    target: Point3,
    weight = 1,
    maxDegrees = 180,
  ) {
    if (!finite(target) || !finite(localAxis) || ![weight, maxDegrees].every(Number.isFinite))
      return;
    const joint = this.socket(pose, name);
    const local = rotate(inverse(joint.rotation), minus(target, joint.position));
    const turn = between(localAxis, local);
    const angle = (Math.acos(Math.min(1, Math.abs(turn[3]))) * 2) / radians;
    const w = clamp(weight, 0, 1) * clamp(maxDegrees / Math.max(angle, epsilon), 0, 1);
    const row = pose[name]!;
    row.rotation = normalize(combine(row.rotation, slerp(identity, turn, w)));
  }
  /** Analytic two-link IK, no stretch. Target, pole and residual use model space. */
  twoBone(pose: AnimationPose, end: string, goal: ChainTarget): ChainResult {
    const mid = this.parents[end];
    const start = mid && this.parents[mid];
    if (!mid || !start) throw new Error("End effector requires two ancestors: " + end);
    // The solve only rotates this chain. Share the untouched ancestor path between both passes.
    const ancestor = this.parents[start];
    const parent = ancestor ? this.socket(pose, ancestor) : undefined;
    const root = parent ? compose(parent, pose[start]!) : pose[start]!,
      middle = compose(root, pose[mid]!),
      tip = compose(middle, pose[end]!);
    const { target, pole, orientation, bend = [0, 180] } = goal;
    const w = clamp(goal.weight ?? 1, 0, 1);
    const a = minus(middle.position, root.position),
      b = minus(tip.position, middle.position);
    const l = length(a),
      m = length(b);
    if (
      !finite(target) ||
      !finite(pole) ||
      !Number.isFinite(w) ||
      !bend.every(Number.isFinite) ||
      (orientation && !finite(orientation)) ||
      bend[0] < 0 ||
      bend[1] > 180 ||
      bend[0] > bend[1]
    )
      throw new RangeError("Invalid chain target");
    const report = (position: Point3) => {
      const residual = length(minus(target, position));
      return { position, residual, reached: residual < 1e-4 };
    };
    if (w === 0 || l < epsilon || m < epsilon) return report(tip.position);
    const to = minus(target, root.position);
    const axis = unit(to, unit(plus(a, b), unit(a)));
    const distance = (degrees: number) =>
      Math.sqrt(Math.max(0, l * l + m * m + 2 * l * m * Math.cos(degrees * radians)));
    const reach = Math.max(epsilon, clamp(length(to), distance(bend[1]), distance(bend[0])));
    const projected = (v: Point3) => plus(v, axis, -dot(v, axis));
    const dir = unit(projected(minus(pole, root.position)), unit(projected(a), ortho(axis)));
    const along = (l * l - m * m + reach * reach) / (2 * reach);
    const toward = plus(scale(axis, along), dir, Math.sqrt(Math.max(0, l * l - along * along)));
    const first = between(a, toward);
    const second = between(rotate(first, b), minus(scale(axis, reach), toward));
    const parentRotation = combine(root.rotation, inverse(pose[start]!.rotation));
    const solved = combine(first, root.rotation);
    const newStart = combine(inverse(parentRotation), solved);
    const newMid = combine(inverse(solved), combine(second, combine(first, middle.rotation)));
    pose[start]!.rotation = slerp(pose[start]!.rotation, newStart, w);
    pose[mid]!.rotation = slerp(pose[mid]!.rotation, newMid, w);
    const finalRoot = parent ? compose(parent, pose[start]!) : pose[start]!;
    const finalMid = compose(finalRoot, pose[mid]!);
    if (orientation)
      pose[end]!.rotation = slerp(
        pose[end]!.rotation,
        combine(inverse(finalMid.rotation), normalize(orientation)),
        w,
      );
    return report(compose(finalMid, pose[end]!).position);
  }
}
