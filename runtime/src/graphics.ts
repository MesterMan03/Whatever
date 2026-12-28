import { _native } from "./transport.ts";
import { graphicsWrite } from "./typed.ts";

const ids = new WeakMap<object, number>();
function id(resource: object): number {
  const value = ids.get(resource);
  if (value === undefined) throw Error("Invalid or destroyed graphics resource");
  return value;
}
function call(action: string, fields: object = {}) {
  return _native("graphics", { action, ...fields });
}
function create<K extends string>(kind: K, options: object): Graphics.Resource<K> {
  const handle = call("create", { descriptor: { ...options, kind } });
  const resource = {
    kind,
    get destroyed() {
      return !ids.has(resource);
    },
    destroy() {
      if (!ids.has(resource)) return;
      call("destroy", { id: id(resource) });
      ids.delete(resource);
    },
  };
  ids.set(resource, handle);
  return resource;
}
function write(resource: object, data: Graphics.Data, fields: object) {
  const bytes = ArrayBuffer.isView(data)
    ? new Uint8Array(data.buffer, data.byteOffset, data.byteLength)
    : new Uint8Array(data);
  graphicsWrite(JSON.stringify({ id: id(resource), ...fields }), bytes);
}
function initialize<T extends Graphics.Resource<string> & { write(data: Graphics.Data): void }>(
  resource: T,
  data?: Graphics.Data,
): T {
  if (data !== undefined) {
    try {
      resource.write(data);
    } catch (error) {
      resource.destroy();
      throw error;
    }
  }
  return resource;
}
function draws(items: readonly Graphics.Draw[]) {
  return items.map(({ pipeline, bindings, buffers, indices, ...draw }) => ({
    ...draw,
    pipeline: id(pipeline),
    indices: indices && { ...indices, buffer: id(indices.buffer) },
    bindings: bindings?.map(id),
    buffers: buffers?.map(id),
  }));
}
function pass<K extends "renderPass" | "computePass">(kind: K, options: object) {
  const resource = create(kind, options);
  return Object.assign(resource, {
    setEnabled(enabled: boolean) {
      call("enable", { id: id(resource), enabled });
    },
    timing(): { frame: number; ms: number } | null {
      return call("passTime", { id: id(resource) });
    },
    invalidate() {
      call("invalidate", { id: id(resource) });
    },
  });
}

/** Retained GPU resources scoped to the calling mod and its current world. */
export namespace Graphics {
  export type Data = ArrayBuffer | ArrayBufferView;
  export type ColorFormat =
    | "rgba8unorm"
    | "rgba8unorm-srgb"
    | "r8unorm"
    | "rg8unorm"
    | "rgba16float";
  export type Resource<K extends string> = {
    readonly kind: K;
    readonly destroyed: boolean;
    destroy(): void;
  };
  export type Buffer = Resource<"buffer"> & {
    readonly size: number;
    write(data: Data, byteOffset?: number): void;
    loadAsset(path: string): void;
  };
  export type Region = { x: number; y: number; width: number; height: number };
  export type Texture = Resource<"texture"> & {
    loadAsset(path: string): void;
    readonly width: number;
    readonly height: number;
    write(data: Data): void;
    writeRegion(region: Region, data: Data): void;
  };
  export type RenderTarget = Resource<"target"> & {
    readonly width: number;
    readonly height: number;
  };
  export type Surface = Resource<"surface"> & { readonly name: string };
  export type Sampler = Resource<"sampler">;
  export type Pipeline = Resource<"pipeline">;
  export type ComputePipeline = Resource<"computePipeline">;
  export type Binding = Buffer | Texture | RenderTarget | Sampler;
  export type BindingType =
    | "uniform"
    | "storage"
    | "texture"
    | "textureArray"
    | "depth"
    | "sampler"
    | "comparisonSampler";
  export type Attribute = {
    location: number;
    offset: number;
    format:
      | "float32"
      | "float32x2"
      | "float32x3"
      | "float32x4"
      | "uint32"
      | "uint32x2"
      | "uint32x3"
      | "uint32x4"
      | "unorm8x4";
  };
  export type Layout = {
    stride: number;
    stepMode?: "vertex" | "instance";
    attributes: readonly Attribute[];
  };
  export type PipelineOptions = {
    /** WGSL in this mod or a direct dependency. Group 2 binding 0 supplies scene lighting in main fragments. */
    shader: string;
    vertex?: string;
    fragment?: string;
    topology?: "triangle-list" | "triangle-strip" | "line-list" | "line-strip" | "point-list";
    cull?: "none" | "front" | "back";
    blend?: "opaque" | "alpha" | "add";
    /** Disable color writes for depth prepasses, including alpha-tested geometry. */
    colorWrite?: boolean;
    depthWrite?: boolean;
    depthCompare?: "less" | "less-equal" | "greater" | "greater-equal" | "equal" | "always";
    buffers?: readonly Layout[];
    bindings?: readonly BindingType[];
  };
  export type Indices = {
    buffer: Buffer;
    format?: "uint16" | "uint32";
    count: number;
    first?: number;
    baseVertex?: number;
  };
  export type Draw = {
    pipeline: Pipeline;
    bindings?: readonly Binding[];
    buffers?: readonly Buffer[];
    instanceCount?: number;
    firstInstance?: number;
  } & (
    | { vertexCount: number; firstVertex?: number; indices?: never }
    | { indices: Indices; vertexCount?: never; firstVertex?: never }
  );
  export type PassOptions = { enabled?: boolean; update?: "always" | "manual" };
  export type RenderPassOptions = PassOptions & {
    /** With both targets omitted, draw into the scene with its camera and depth. */
    color?: RenderTarget;
    depth?: RenderTarget;
    /** Scene passes only. Opt into named camera feeds (including mirror targets).
     * Defaults to main. Budgeted planar glass never replays custom draws. */
    visibility?: "main" | "camera" | "both";
    /** 4 resolves into color and allocates private multisampled depth. Omit depth. */
    samples?: 1 | 4;
    clearColor?: readonly [number, number, number, number];
    clearDepth?: number;
    draws: readonly Draw[];
  };
  export type Pass<K extends string> = Resource<K> & {
    setEnabled(enabled: boolean): void;
    invalidate(): void;
    /** Latest measured GPU duration when native profiling is enabled. */
    timing(): { frame: number; ms: number } | null;
  };
  export type RenderPass = Pass<"renderPass"> & { setDraws(draws: readonly Draw[]): void };
  export type ComputePass = Pass<"computePass">;

  export function available(): boolean {
    return call("available");
  }
  /** Logical bytes charged to this mod, its ceiling and live resource count.
   * Includes private multisample attachments. This is not device-wide VRAM usage. */
  export function memoryUsage(): { bytes: number; limit: number; resources: number } {
    return call("memoryUsage");
  }
  /** Queue a native RGBA8 target export to private mod storage. */
  export function exportPng(target: RenderTarget, path: string): void {
    call("exportPng", { id: id(target), path });
  }
  /** Queue the next complete player frame, including UI, to private mod storage.
   * Requires a trusted native client and a copyable 8-bit presentation surface. */
  export function capturePng(path: string): void {
    call("capturePng", { path });
  }
  export function pngStatus(): "idle" | "pending" | "saved" {
    return call("pngStatus");
  }
  export function createBuffer({ size, data }: { size: number; data?: Data }): Buffer {
    const handle = create("buffer", { size });
    return initialize(
      Object.assign(handle, {
        size,
        loadAsset(path: string) {
          call("loadAsset", { id: id(handle), path });
        },
        write(data: Data, byteOffset = 0) {
          write(handle, data, { offset: byteOffset });
        },
      }),
      data,
    );
  }
  export function createTexture({
    width,
    height,
    format,
    mipLevels,
    layers,
    data,
  }: {
    width: number;
    height: number;
    format?: ColorFormat;
    mipLevels?: number;
    layers?: number;
    data?: Data;
  }): Texture {
    const handle = create("texture", { width, height, format, mipLevels, layers });
    return initialize(
      Object.assign(handle, {
        width,
        height,
        loadAsset(path: string) {
          call("loadAsset", { id: id(handle), path });
        },
        write(data: Data) {
          write(handle, data, {});
        },
        writeRegion(region: Region, data: Data) {
          write(handle, data, { region });
        },
      }),
      data,
    );
  }
  export function createRenderTarget(options: {
    width: number;
    height: number;
    format?: ColorFormat | "depth32float";
    /** Earlier passes may sample the last completed contents before a later writer. */
    history?: boolean;
  }): RenderTarget {
    const { width, height } = options;
    return Object.assign(create("target", options), { width, height });
  }
  export function createSampler(
    options: {
      filter?: "nearest" | "linear";
      address?: "clamp" | "repeat" | "mirror";
      anisotropy?: number;
      /** Creates a comparison sampler for depth textures. */
      compare?: PipelineOptions["depthCompare"];
    } = {},
  ): Sampler {
    return create("sampler", options);
  }
  /** Expose a color image through the existing mesh and sprite cameraFeed field. */
  export function createSurface({
    name,
    texture,
    sampler,
  }: {
    name: string;
    texture: Texture | RenderTarget;
    sampler: Sampler;
  }): Surface {
    return Object.assign(create("surface", { name, texture: id(texture), sampler: id(sampler) }), {
      name,
    });
  }
  export function createPipeline(options: PipelineOptions): Pipeline {
    return create("pipeline", options);
  }
  export function createRenderPass({
    color,
    depth,
    draws: items,
    ...options
  }: RenderPassOptions): RenderPass {
    const handle = pass("renderPass", {
      ...options,
      color: color && id(color),
      depth: depth && id(depth),
      draws: draws(items),
    });
    return Object.assign(handle, {
      setDraws(items: readonly Draw[]) {
        call("draws", { id: id(handle), draws: draws(items) });
      },
    });
  }
  let binaryReadback = false;
  /** Dispatch disabled compute passes in sequence, once, before retained passes.
   * The returned range is sampled after the final dispatch. One outstanding request per mod. */
  export function submitCompute(
    steps: readonly { pass: ComputePass; groups: readonly [number, number, number] }[],
    buffer: Buffer,
    byteOffset = 0,
    byteLength = buffer.size - byteOffset,
  ): void {
    binaryReadback = call("dispatch", {
      steps: steps.map((step) => ({ id: id(step.pass), groups: step.groups })),
      buffer: id(buffer),
      offset: byteOffset,
      length: byteLength,
    });
  }
  /** Nonblocking. A completed result is consumed exactly once. */
  export function pollCompute(): Uint8Array | undefined {
    const bytes = binaryReadback
      ? graphicsWrite('{"action":"pollCompute"}', new Uint8Array(0))
      : new Uint8Array(call("pollCompute"));
    return bytes?.length ? bytes : undefined;
  }
  /** Compute resources use group 0 in declaration order. */
  export function createComputePipeline(options: {
    shader: string;
    entry?: string;
    bindings: readonly (BindingType | "writeStorage")[];
  }): ComputePipeline {
    return create("computePipeline", options);
  }
  export function createComputePass({
    pipeline,
    bindings,
    ...options
  }: PassOptions & {
    pipeline: ComputePipeline;
    bindings: readonly Binding[];
    groups: readonly [number, number, number];
  }): ComputePass {
    return pass("computePass", { ...options, pipeline: id(pipeline), bindings: bindings.map(id) });
  }
}
