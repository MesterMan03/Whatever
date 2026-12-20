import { scriptFields, type HostFields } from "./host-fields.ts";
import type { Upscaler } from "./components/window.ts";
import { _now, _memory, _native } from "./transport.ts";
import { immutable, type DeepReadonly } from "./scene-store.ts";
export interface FrameTimings {
  /** Counts rendered world frames, regardless of inserted frames. */
  frameNumber: number;
  /** Successful surface presents, including generated frames. */
  presentedFrames: number;
  /** Successful presentations of interpolated frames only. */
  generatedFrames: number;
  /** 3D resolution before reconstruction and native-size UI. */
  renderWidth: number;
  renderHeight: number;
  /** Effective provider after hardware and scale checks. */
  upscaler: "native" | Exclude<Upscaler, "auto">;
  requestedUpscaler: Upscaler;
  /** Active frame generator. Motion is the portable engine fallback. */
  frameGenerator: "off" | "fsr3" | "motion";
  frameMs: number;
  cpuMs: number;
  acquireMs: number;
  encodeMs: number;
  submitMs: number;
  presentMs: number;
  /** Actual scene submissions after automatic mesh instancing. */
  drawCalls: number;
  /** Visible draw items before combining compatible mesh primitives. */
  unbatchedDrawCalls: number;
  width: number;
  height: number;
  vsync: boolean;
  fpsCap: number | null;
  adapter: string;
  /** Latest completed world submission. This result can lag the CPU frame. */
  gpuMs: number | null;
  gpuFrame: number | null;
  /** Shared planar glass. Optional hardware times belong to gpuFrame. */
  reflections: {
    candidates: number;
    occluded: number;
    visible: number;
    planes: number;
    cached: number;
    deferred: number;
    passes: number;
    pixels: number;
    draws: number;
    triangles: number;
    sourceTriangles: number;
    meshes: number;
    culledMeshes: number;
    lodMeshes: number;
    dropped: number;
    prepareMs: number;
    encodeMs: number;
    gpuFrame: number | null;
    gpuMs: number | null;
  };
  /** Local-light candidates after view culling. Tile counts precede the per-pixel depth test. */
  lighting: {
    active: number;
    visible: number;
    overflow: number;
    maxTileLights: number;
    probes: number;
    baked: number;
    shadowFaces: number;
    shadowDraws: number;
    shadowOverflow: number;
    uploadBytes: number;
    prepareMs: number;
  };
}
export interface TickTimings {
  /** Native collection is on. Can lag a toggle by one tick. */
  profiling: boolean;
  tickNumber: number;
  tickRate: number;
  totalMs: number;
  scriptsMs: number;
  commandsMs: number;
  physicsMs: number;
  presentationMs: number;
  /** @deprecated Replication removed. Always zero. */
  snapshotMs: number;
  /** @deprecated Replication removed. Always zero. */
  snapshotBytes: number;
  commands: number;
  entities: number;
  hosts: number;
  build: string;
  platform: string;
  frame: FrameTimings | null;
}
export interface MemoryUsage {
  backend: "wasm" | "jsc" | "browser";
  linearMemoryBytes: number | null;
  heapUsedBytes: number | null;
  heapCapacityBytes: number | null;
  /** @deprecated Backend-dependent legacy size. */
  heapUsed: number;
  /** @deprecated Legacy capacity estimate. Process RSS is unavailable. */
  rss: number;
}
let latest: DeepReadonly<TickTimings> | null = null;
let runtime = { tickNumber: 0, snapshotMs: 0, scriptMs: 0 };
export type HostTimings = HostFields<Omit<TickTimings, "frame">> & {
  frame: HostFields<FrameTimings> | null;
};
export function _performance(sample: HostTimings): void {
  const data = scriptFields(sample);
  latest = immutable({ ...data, frame: data.frame && scriptFields(data.frame) });
}
export function _runtimePerformance(sample: typeof runtime): void {
  runtime = Object.freeze(sample);
}
/** Native engine CPU measurements and a monotonic millisecond clock. */
export const Profiler = {
  now: _now,
  /** True while the native profiler is recording this simulation. */
  get recording(): boolean {
    return latest?.profiling === true;
  },
  /** Label synchronous work in the current mod. The span ends even if work throws. */
  measure<T>(name: string, work: () => T): T {
    if (latest?.profiling !== true) return work();
    _native("profile_scope", { begin: name.slice(0, 96) });
    try {
      return work();
    } finally {
      _native("profile_scope");
    }
  },
  latest(): DeepReadonly<TickTimings> | null {
    return latest;
  },
  runtime(): Readonly<typeof runtime> {
    return runtime;
  },
  memory(): Readonly<MemoryUsage> {
    return Object.freeze(scriptFields(_memory()));
  },
};
