import {
  type AnimationPose,
  type JointPose,
  type Point3,
  type Rotation4,
  Skeleton,
  PoseMath,
} from "./pose.ts";

export interface AnimationKey {
  time: number;
  position?: Point3;
  rotation?: Rotation4;
  scale?: Point3;
}
export interface AnimationClip {
  duration: number;
  loop?: boolean;
  tracks?: Readonly<Record<string, readonly AnimationKey[]>>;
  markers?: readonly { time: number; name: string }[];
  /** Optional procedural pass after sampling keyed tracks. Local transforms only. */
  sample?: (pose: AnimationPose, seconds: number, rig: Skeleton) => void;
}
export interface AnimationMarker {
  clip: string;
  name: string;
  loop: number;
  layer: string;
}
export interface PlayOptions {
  fade?: number;
  speed?: number;
  start?: number;
  restart?: boolean;
  layer?: string;
  mask?: readonly string[];
  weight?: number;
}
type Layer = {
  name: string;
  pose: AnimationPose;
  from?: AnimationPose;
  fade: number;
  age: number;
  playhead: number;
  speed: number;
  weight: number;
  mask?: readonly string[];
  stopping?: number;
};

function keyValue(row: AnimationKey, rest: JointPose) {
  return {
    position: row.position ?? rest.position,
    rotation: row.rotation ?? rest.rotation,
    scale: row.scale ?? rest.scale,
  };
}
function sample(clip: AnimationClip, time: number, rig: Skeleton): AnimationPose {
  const pose = rig.pose();
  for (const name in clip.tracks) {
    const track = clip.tracks[name]!;
    if (!track.length) continue;
    const rest = rig.rest[name]!;
    let i = 0;
    while (i + 1 < track.length && track[i + 1]!.time <= time) i++;
    const a = track[i]!,
      b = track[i + 1] ?? a;
    const t = a === b ? 0 : Math.max(0, (time - a.time) / (b.time - a.time));
    pose[name] = PoseMath.mix(keyValue(a, rest), keyValue(b, rest), t);
  }
  clip.sample?.(pose, time, rig);
  return pose;
}
function elapsed(clip: AnimationClip, time: number) {
  return clip.loop ? time % clip.duration : Math.min(time, clip.duration);
}
function blend(
  pose: AnimationPose,
  source: AnimationPose,
  weight: number,
  mask?: readonly string[],
) {
  if (weight <= 0) return;
  for (const name of mask ?? Object.keys(source)) {
    if (pose[name] && source[name]) pose[name] = PoseMath.mix(pose[name]!, source[name]!, weight);
  }
}
function check(v: number, min = 0, max = Infinity) {
  if (!Number.isFinite(v) || v < min || v > max)
    throw new RangeError("Invalid animation parameter: " + v);
  return v;
}
/** Per-instance playheads and pose buffers. Clip data may be shared. */
export class AnimationController {
  readonly rig: Skeleton;
  readonly clips: Readonly<Record<string, AnimationClip>>;
  pose: AnimationPose;
  readonly markers: AnimationMarker[] = [];
  private layers = new Map<string, Layer>();
  constructor(rig: Skeleton, clips: Readonly<Record<string, AnimationClip>>) {
    this.rig = rig;
    this.clips = clips;
    this.pose = rig.pose();
    for (const [name, clip] of Object.entries(clips)) {
      if (!Number.isFinite(clip.duration) || clip.duration <= 0)
        throw new RangeError("Invalid duration: " + name);
      let last = 0;
      for (const row of clip.markers ?? []) last = check(row.time, last, clip.duration);
      for (const [joint, keys] of Object.entries(clip.tracks ?? {})) {
        if (!rig.rest[joint]) throw new Error("Missing joint: " + joint);
        let previous = -1;
        for (const row of keys) {
          if (
            row.time <= previous ||
            [row.position, row.scale, row.rotation].some((v) => v && !v.every(Number.isFinite))
          )
            throw new Error("Invalid key: " + joint);
          previous = check(row.time, 0, clip.duration);
        }
      }
    }
  }
  play(name: string, options: PlayOptions = {}) {
    const clip = this.clips[name];
    if (!Object.hasOwn(this.clips, name) || !clip) throw new Error("Unknown clip: " + name);
    const layer = options.layer ?? "base";
    const current = this.layers.get(layer);
    if (options.mask?.some((key) => !this.rig.rest[key]))
      throw new Error("Unknown joint in layer mask");
    const speed = check(options.speed ?? 1),
      weight = check(options.weight ?? 1, 0, 1);
    if (current?.name === name && !options.restart && current.stopping === undefined) {
      current.speed = speed;
      current.weight = weight;
      current.mask = options.mask;
      return this;
    }
    const playhead = check(options.start ?? 0, 0, clip.duration);
    const fade = check(options.fade ?? 0);
    const from = fade > 0 ? this.rig.pose(current?.pose ?? this.pose) : undefined;
    this.layers.set(layer, {
      name,
      pose: from ?? sample(clip, playhead, this.rig),
      from,
      playhead,
      speed,
      weight,
      age: 0,
      fade,
      mask: options.mask,
    });
    return this;
  }
  stop(layer = "base", fade = 0) {
    const current = this.layers.get(layer);
    if (current && check(fade) > 0) {
      current.stopping = fade;
      current.age = 0;
      current.from = undefined;
    } else this.layers.delete(layer);
    return this;
  }
  status(layer = "base") {
    const row = this.layers.get(layer);
    if (!row) return null;
    const clip = this.clips[row.name]!;
    return {
      name: row.name,
      time: elapsed(clip, row.playhead),
      finished: !clip.loop && row.playhead >= clip.duration,
    };
  }
  /** Seeking skips intervening markers. Use update(0) to sample without advancing. */
  seek(seconds: number, layer = "base") {
    const row = this.layers.get(layer);
    if (row) row.playhead = check(seconds, 0, this.clips[row.name]!.duration);
    return this;
  }
  reset() {
    this.layers.clear();
    this.markers.length = 0;
    this.pose = this.rig.pose();
    return this;
  }
  update(dt: number) {
    check(dt);
    this.markers.length = 0;
    // A single unmasked base layer overwrites the entire pose. Only allocate
    // a bind pose for blending when a layer actually needs one.
    let output: AnimationPose | undefined;
    for (const [layer, row] of this.layers) {
      const clip = this.clips[row.name]!;
      const prev = row.playhead;
      const next = check(prev + dt * row.speed);
      const begin = clip.loop ? Math.floor(prev / clip.duration) : 0;
      const finish = clip.loop ? Math.floor(next / clip.duration) : 0;
      if (finish - begin > 4096 || !Number.isSafeInteger(finish))
        throw new RangeError("Animation step too large");
      if (row.stopping === undefined && clip.markers?.length && next > prev) {
        for (let loop = begin; loop <= finish; loop++) {
          for (const marker of clip.markers) {
            const t = loop * clip.duration + marker.time;
            if (t > prev && t <= next)
              this.markers.push({ clip: row.name, name: marker.name, loop, layer });
          }
        }
      }
      row.age += dt;
      row.playhead = clip.loop ? next : Math.min(next, clip.duration);
      let weight = row.weight;
      if (row.stopping !== undefined) {
        weight *= Math.max(0, 1 - row.age / row.stopping);
        if (weight === 0) {
          this.layers.delete(layer);
          continue;
        }
      }
      row.pose = sample(clip, elapsed(clip, row.playhead), this.rig);
      if (row.from && row.age < row.fade) blend(row.pose, row.from, 1 - row.age / row.fade);
      else row.from = undefined;
      if (layer === "base" && weight === 1 && !row.mask && this.layers.size === 1)
        output = this.rig.pose(row.pose);
      else blend((output ??= this.rig.pose()), row.pose, weight, row.mask);
    }
    this.pose = output ?? this.rig.pose();
    return this.pose;
  }
}
