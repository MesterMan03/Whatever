import {
  _pose,
  _submitPositions,
  _native,
  _readComponentRow,
  _requestNow,
  poseEpoch,
  _turn,
} from "../transport.ts";
import { liveQuery, createQuery } from "../columns.ts";
import { liveValue } from "../live.ts";
import {
  worldTransform,
  canonical,
  immutable,
  listEntityIds,
  queryEntityIds,
  queryTagIds,
  readMetadata,
  entityAlive,
  sceneRevision,
  SceneSnapshot,
  type ComponentSnapshot,
} from "../scene-store.ts";
import {
  Component,
  _serializeComponent,
  _componentId,
  _hydrateComponent,
  _editComponentDraft,
  _patchScalar,
  _componentFields,
  _componentReference,
  type ComponentClass,
} from "../component.ts";
import { _startupScene } from "../shared.ts";
import type { NativeComponentData, QueryResult } from "../types.ts";
import { _pending, type Pending } from "../pending.ts";
import { EntityRef, type EntityReference, type ComponentValue } from "../references.ts";
import {
  _send,
  nextReqId,
  _tagCallbacks,
  _entityListCallbacks,
  _componentGetCallbacks,
  _componentQueryCallbacks,
  _entityParentCallbacks,
  _entityChildrenCallbacks,
  _sceneCallbacks,
  type LoadedSceneData,
} from "../shared.ts";

export namespace BuiltInComponents {
  export const TRANSFORM_ID = "core:transform";
  export const SPRITE_RENDERER_ID = "core:sprite_renderer";
  export const TEXT_RENDERER_ID = "core:text_renderer";
  export const CAMERA_ID = "core:camera";

  /** Transform component. Returned by `getComponent("core:transform")` as immutable data. */
  export class Transform implements NativeComponentData {
    readonly id = TRANSFORM_ID;
    position: [number, number, number];
    rotation: [number, number, number, number];
    scale: [number, number, number];

    constructor(
      init: {
        position?: [number, number, number];
        rotation?: [number, number, number, number];
        scale?: [number, number, number];
      } = {},
    ) {
      this.position = init.position ?? [0, 0, 0];
      this.rotation = init.rotation ?? [0, 0, 0, 1];
      this.scale = init.scale ?? [1, 1, 1];
    }

    // --- Position ---

    getX(): number {
      return this.position[0];
    }
    setX(x: number): this {
      this.position[0] = x;
      return this;
    }
    addX(x: number): this {
      this.position[0] += x;
      return this;
    }
    getY(): number {
      return this.position[1];
    }
    setY(y: number): this {
      this.position[1] = y;
      return this;
    }
    addY(y: number): this {
      this.position[1] += y;
      return this;
    }
    getZ(): number {
      return this.position[2];
    }
    setZ(z: number): this {
      this.position[2] = z;
      return this;
    }
    addZ(z: number): this {
      this.position[2] += z;
      return this;
    }

    /** Returns a copy of the position as [x, y, z]. */
    getPosition(): [number, number, number] {
      return [this.position[0], this.position[1], this.position[2]];
    }

    /** Set all three position components at once. Chainable. */
    setPosition(x: number, y: number, z: number): this {
      this.position = [x, y, z];
      return this;
    }

    // --- Scale ---

    getScaleX(): number {
      return this.scale[0];
    }
    setScaleX(x: number): this {
      this.scale[0] = x;
      return this;
    }
    getScaleY(): number {
      return this.scale[1];
    }
    setScaleY(y: number): this {
      this.scale[1] = y;
      return this;
    }
    getScaleZ(): number {
      return this.scale[2];
    }
    setScaleZ(z: number): this {
      this.scale[2] = z;
      return this;
    }

    /** Returns a copy of the scale tuple. */
    getScale(): [number, number, number] {
      return [this.scale[0], this.scale[1], this.scale[2]];
    }

    /** Set all three scale components. Chainable. */
    setScale(x: number, y: number, z: number): this {
      this.scale = [x, y, z];
      return this;
    }

    /** Set all three scale components to the same value. Chainable. */
    setScaleUniform(s: number): this {
      this.scale = [s, s, s];
      return this;
    }

    // --- Distance ---

    /** Euclidean distance between this transform's position and another's. */
    distance(other: Transform): number {
      const dx = this.position[0] - other.position[0];
      const dy = this.position[1] - other.position[1];
      const dz = this.position[2] - other.position[2];
      return Math.sqrt(dx * dx + dy * dy + dz * dz);
    }

    // --- Rotation: raw quaternion (xyzw) ---

    /** Returns a copy of the raw quaternion as [x, y, z, w]. */
    getRotation(): [number, number, number, number] {
      return [this.rotation[0], this.rotation[1], this.rotation[2], this.rotation[3]];
    }

    /** Set the raw quaternion directly. Chainable. */
    setRotation(x: number, y: number, z: number, w: number): this {
      this.rotation = [x, y, z, w];
      return this;
    }

    // --- Rotation: Euler angles (intrinsic XYZ / extrinsic ZYX, radians) ---

    /**
     * Decompose the current quaternion into intrinsic XYZ Euler angles in radians.
     * Returns [rx, ry, rz] — pitch around X, then yaw around Y, then roll around Z.
     * Near gimbal-lock (ry ≈ ±90°) rx and rz may be unstable.
     */
    getEulerRadians(): [number, number, number] {
      const [qx, qy, qz, qw] = this.rotation;
      const rx = Math.atan2(2 * (qw * qx + qy * qz), 1 - 2 * (qx * qx + qy * qy));
      const sinPitch = Math.max(-1, Math.min(1, 2 * (qw * qy - qz * qx)));
      const ry = Math.asin(sinPitch);
      const rz = Math.atan2(2 * (qw * qz + qx * qy), 1 - 2 * (qy * qy + qz * qz));
      return [rx, ry, rz];
    }

    /**
     * Set rotation from intrinsic XYZ Euler angles in radians (equivalent to extrinsic ZYX,
     * i.e. q = Qz·Qy·Qx). Consistent with `getEulerRadians`. Chainable.
     */
    setEulerRadians(rx: number, ry: number, rz: number): this {
      const cx = Math.cos(rx / 2),
        sx = Math.sin(rx / 2);
      const cy = Math.cos(ry / 2),
        sy = Math.sin(ry / 2);
      const cz = Math.cos(rz / 2),
        sz = Math.sin(rz / 2);
      this.rotation = [
        sx * cy * cz - cx * sy * sz,
        cx * sy * cz + sx * cy * sz,
        cx * cy * sz - sx * sy * cz,
        cx * cy * cz + sx * sy * sz,
      ];
      return this;
    }

    // --- Rotation: Euler angles (degrees) ---

    /** Decompose the current quaternion into intrinsic XYZ Euler angles in degrees. */
    getEulerDegrees(): [number, number, number] {
      const r = this.getEulerRadians();
      return [(r[0] * 180) / Math.PI, (r[1] * 180) / Math.PI, (r[2] * 180) / Math.PI];
    }

    /** Set rotation from intrinsic XYZ Euler angles in degrees. Chainable. */
    setEulerDegrees(x: number, y: number, z: number): this {
      return this.setEulerRadians((x * Math.PI) / 180, (y * Math.PI) / 180, (z * Math.PI) / 180);
    }

    // --- Rotation: incremental world-space helpers ---

    /** Rotate by `degrees` around the world X axis. Chainable. */
    rotateX(degrees: number): this {
      const r = (degrees * Math.PI) / 180;
      const s = Math.sin(r / 2),
        c = Math.cos(r / 2);
      return this._leftMultiply(s, 0, 0, c);
    }

    /** Rotate by `degrees` around the world Y axis. Chainable. */
    rotateY(degrees: number): this {
      const r = (degrees * Math.PI) / 180;
      const s = Math.sin(r / 2),
        c = Math.cos(r / 2);
      return this._leftMultiply(0, s, 0, c);
    }

    /** Rotate by `degrees` around the world Z axis. Chainable. */
    rotateZ(degrees: number): this {
      const r = (degrees * Math.PI) / 180;
      const s = Math.sin(r / 2),
        c = Math.cos(r / 2);
      return this._leftMultiply(0, 0, s, c);
    }

    private _leftMultiply(ax: number, ay: number, az: number, aw: number): this {
      const [bx, by, bz, bw] = this.rotation;
      this.rotation = [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
      ];
      return this;
    }
  }

  export const MESH_RENDERER_ID = "core:mesh_renderer";
  export const AMBIENT_LIGHT_ID = "core:ambient_light";
  export const DIRECTIONAL_LIGHT_ID = "core:directional_light";
  export const POINT_LIGHT_ID = "core:point_light";

  /** SpriteRenderer component. Returned by `getComponent("core:sprite_renderer")` as immutable data. */
  export class SpriteRenderer implements NativeComponentData {
    readonly id = SPRITE_RENDERER_ID;
    texture: string;
    /** VFS path to a WGSL shader that satisfies the engine shader contract. */
    shader: string;

    constructor(init: { texture?: string; shader: string }) {
      this.texture = init.texture ?? "";
      this.shader = init.shader;
    }

    getTexture(): string {
      return this.texture;
    }
    setTexture(texture: string): this {
      this.texture = texture;
      return this;
    }
    getShader(): string {
      return this.shader;
    }
    setShader(shader: string): this {
      this.shader = shader;
      return this;
    }
  }

  /**
   * MeshRenderer component.  Renders arbitrary geometry loaded from a mesh file.
   *
   * Supported mesh formats (detected by file extension):
   * - `.json`        — `{"vertices":[[x,y,z,u,v],...], "indices":[...]}`
   * - `.obj`         — Wavefront OBJ (materials ignored)
   * - `.glb`/`.gltf` — self-contained static glTF 2.0 scenes with per-primitive base colors
   */
  export class MeshRenderer implements NativeComponentData {
    readonly id = MESH_RENDERER_ID;
    /** VFS path to the mesh file. */
    mesh: string;
    /** VFS path to a WGSL shader that satisfies the engine shader contract. */
    shader: string;
    /** Optional name of a scene in a glTF asset. */
    scene: string | null;
    /** Optional override for the model's base-color textures. */
    texture: string | null;

    constructor(init: {
      mesh?: string;
      shader: string;
      texture?: string | null;
      scene?: string | null;
    }) {
      this.mesh = init.mesh ?? "";
      this.scene = init.scene ?? null;
      this.shader = init.shader;
      this.texture = init.texture ?? null;
    }

    getScene(): string | null {
      return this.scene;
    }
    setScene(scene: string | null): this {
      this.scene = scene;
      return this;
    }
    getMesh(): string {
      return this.mesh;
    }
    setMesh(mesh: string): this {
      this.mesh = mesh;
      return this;
    }
    getShader(): string {
      return this.shader;
    }
    setShader(shader: string): this {
      this.shader = shader;
      return this;
    }
    getTexture(): string | null {
      return this.texture;
    }
    setTexture(texture: string | null): this {
      this.texture = texture;
      return this;
    }
  }

  /**
   * Camera component.  Attach to any entity together with `core:transform` to
   * make it usable as a scene camera.  Call `Engine.setMainCamera(entity.id)`
   * to activate it.
   *
   * The camera looks in the **-Z** direction of its local frame.
   * Position and orientation are derived from the entity's `core:transform`.
   */
  export class Camera implements NativeComponentData {
    readonly id = CAMERA_ID;
    /** Vertical field-of-view in **degrees**. Default: `45`. */
    fovy_degrees: number;
    /** Near clip plane distance. Default: `0.1`. */
    znear: number;
    /** Far clip plane distance. Default: `1000`. */
    zfar: number;

    constructor(init: { fovy_degrees?: number; znear?: number; zfar?: number } = {}) {
      this.fovy_degrees = init.fovy_degrees ?? 45;
      this.znear = init.znear ?? 0.1;
      this.zfar = init.zfar ?? 1000;
    }

    getFov(): number {
      return this.fovy_degrees;
    }
    setFov(degrees: number): this {
      this.fovy_degrees = degrees;
      return this;
    }
    getZNear(): number {
      return this.znear;
    }
    setZNear(v: number): this {
      this.znear = v;
      return this;
    }
    getZFar(): number {
      return this.zfar;
    }
    setZFar(v: number): this {
      this.zfar = v;
      return this;
    }
  }

  /** TextRenderer component. Renders a string at the entity's world-space Transform position. */
  export class TextRenderer implements NativeComponentData {
    readonly id = TEXT_RENDERER_ID;
    text: string;
    /** VFS path to a TTF/OTF font. */
    font: string;
    /** VFS path to a WGSL shader that satisfies the engine shader contract. */
    shader: string;
    font_size: number;
    /** RGBA colour, each channel in `[0.0, 1.0]`. Defaults to opaque white. */
    color: [number, number, number, number];

    constructor(init: {
      text?: string;
      font: string;
      shader: string;
      font_size?: number;
      color?: [number, number, number, number];
    }) {
      this.text = init.text ?? "";
      this.font = init.font;
      this.shader = init.shader;
      this.font_size = init.font_size ?? 24;
      this.color = init.color ?? [1, 1, 1, 1];
    }

    getText(): string {
      return this.text;
    }
    setText(text: string): this {
      this.text = text;
      return this;
    }
    getFont(): string {
      return this.font;
    }
    setFont(font: string): this {
      this.font = font;
      return this;
    }
    getFontSize(): number {
      return this.font_size;
    }
    setFontSize(size: number): this {
      this.font_size = size;
      return this;
    }
    getColor(): [number, number, number, number] {
      return [...this.color];
    }
    setColor(r: number, g: number, b: number, a: number): this {
      this.color = [r, g, b, a];
      return this;
    }
  }

  /** AmbientLight component. Multiple ambient lights are additive. */
  export class AmbientLight implements NativeComponentData {
    readonly id = AMBIENT_LIGHT_ID;
    /** RGB colour, each channel in `[0.0, 1.0]`. Defaults to white. */
    color: [number, number, number];
    /** Multiplier for the colour. Defaults to `0.1`. */
    intensity: number;

    constructor(init: { color?: [number, number, number]; intensity?: number } = {}) {
      this.color = init.color ?? [1, 1, 1];
      this.intensity = init.intensity ?? 0.1;
    }

    getColor(): [number, number, number] {
      return [...this.color];
    }
    setColor(r: number, g: number, b: number): this {
      this.color = [r, g, b];
      return this;
    }
    getIntensity(): number {
      return this.intensity;
    }
    setIntensity(v: number): this {
      this.intensity = v;
      return this;
    }
  }

  /** DirectionalLight component. Simulates an infinitely distant light source (e.g. the sun). */
  export class DirectionalLight implements NativeComponentData {
    readonly id = DIRECTIONAL_LIGHT_ID;
    /** Normalised direction the light travels *towards* (world space). */
    direction: [number, number, number];
    /** RGB colour, each channel in `[0.0, 1.0]`. Defaults to white. */
    color: [number, number, number];
    /** Multiplier for the colour. Defaults to `1.0`. */
    intensity: number;

    constructor(
      init: {
        direction?: [number, number, number];
        color?: [number, number, number];
        intensity?: number;
      } = {},
    ) {
      this.direction = init.direction ?? [0, -1, 0];
      this.color = init.color ?? [1, 1, 1];
      this.intensity = init.intensity ?? 1.0;
    }

    getDirection(): [number, number, number] {
      return [...this.direction];
    }
    setDirection(x: number, y: number, z: number): this {
      this.direction = [x, y, z];
      return this;
    }
    getColor(): [number, number, number] {
      return [...this.color];
    }
    setColor(r: number, g: number, b: number): this {
      this.color = [r, g, b];
      return this;
    }
    getIntensity(): number {
      return this.intensity;
    }
    setIntensity(v: number): this {
      this.intensity = v;
      return this;
    }
  }

  /**
   * PointLight component. Emits light in all directions from the entity's `core:transform` position.
   * Attenuation is quadratic, falling off to zero at `range` units.
   */
  export class PointLight implements NativeComponentData {
    readonly id = POINT_LIGHT_ID;
    /** RGB colour, each channel in `[0.0, 1.0]`. Defaults to white. */
    color: [number, number, number];
    /** Multiplier for the colour. Defaults to `1.0`. */
    intensity: number;
    /** Distance (in world units) at which the light reaches zero. Defaults to `10`. */
    range: number;

    constructor(
      init: { color?: [number, number, number]; intensity?: number; range?: number } = {},
    ) {
      this.color = init.color ?? [1, 1, 1];
      this.intensity = init.intensity ?? 1.0;
      this.range = init.range ?? 10;
    }

    getColor(): [number, number, number] {
      return [...this.color];
    }
    setColor(r: number, g: number, b: number): this {
      this.color = [r, g, b];
      return this;
    }
    getIntensity(): number {
      return this.intensity;
    }
    setIntensity(v: number): this {
      this.intensity = v;
      return this;
    }
    getRange(): number {
      return this.range;
    }
    setRange(v: number): this {
      this.range = v;
      return this;
    }
  }
}

export interface ComponentRegistry {
  "core:world_transform": {
    readonly position: readonly [number, number, number];
    readonly rotation: readonly [number, number, number, number];
    readonly scale: readonly [number, number, number];
  };
  "core:entity": {
    readonly id: "core:entity";
    readonly enabled: boolean;
    readonly active: boolean;
  };
  [BuiltInComponents.TRANSFORM_ID]: BuiltInComponents.Transform;
  [BuiltInComponents.SPRITE_RENDERER_ID]: BuiltInComponents.SpriteRenderer;
  [BuiltInComponents.TEXT_RENDERER_ID]: BuiltInComponents.TextRenderer;
  [BuiltInComponents.CAMERA_ID]: BuiltInComponents.Camera;
  [BuiltInComponents.MESH_RENDERER_ID]: BuiltInComponents.MeshRenderer;
  [BuiltInComponents.AMBIENT_LIGHT_ID]: BuiltInComponents.AmbientLight;
  [BuiltInComponents.DIRECTIONAL_LIGHT_ID]: BuiltInComponents.DirectionalLight;
  [BuiltInComponents.POINT_LIGHT_ID]: BuiltInComponents.PointLight;
}

// Accepted data shapes for setComponent — plain objects and class instances both satisfy this.
export interface ComponentSetRegistry {
  [BuiltInComponents.TRANSFORM_ID]: {
    position: [number, number, number];
    rotation: [number, number, number, number];
    scale: [number, number, number];
  };
  [BuiltInComponents.SPRITE_RENDERER_ID]: { texture: string; shader: string };
  [BuiltInComponents.TEXT_RENDERER_ID]: {
    text: string;
    font: string;
    shader: string;
    font_size?: number;
    color?: [number, number, number, number];
  };
  [BuiltInComponents.CAMERA_ID]: { fovy_degrees?: number; znear?: number; zfar?: number };
  [BuiltInComponents.MESH_RENDERER_ID]: { mesh: string; shader: string; texture?: string | null };
  [BuiltInComponents.AMBIENT_LIGHT_ID]: { color?: [number, number, number]; intensity?: number };
  [BuiltInComponents.DIRECTIONAL_LIGHT_ID]: {
    direction?: [number, number, number];
    color?: [number, number, number];
    intensity?: number;
  };
  [BuiltInComponents.POINT_LIGHT_ID]: {
    color?: [number, number, number];
    intensity?: number;
    range?: number;
  };
}

// Converts raw component JSON into the appropriate class instance for built-in types.
export const _componentHydrators: Record<string, (data: any) => any> = {
  "core:world_transform": (data) => new BuiltInComponents.Transform(data),
  "core:transform": (data) => new BuiltInComponents.Transform(data),
  "core:sprite_renderer": (data) => new BuiltInComponents.SpriteRenderer(data),
  "core:text_renderer": (data) => new BuiltInComponents.TextRenderer(data),
  "core:camera": (data) => new BuiltInComponents.Camera(data),
  "core:mesh_renderer": (data) => new BuiltInComponents.MeshRenderer(data),
  "core:ambient_light": (data) => new BuiltInComponents.AmbientLight(data),
  "core:directional_light": (data) => new BuiltInComponents.DirectionalLight(data),
  "core:point_light": (data) => new BuiltInComponents.PointLight(data),
};

export function hydrateReferences(value: any): any {
  if (Array.isArray(value)) return value.map(hydrateReferences);
  if (value && typeof value === "object") {
    if (
      Object.keys(value).length === 2 &&
      typeof value.$entity === "string" &&
      typeof value.$component === "string"
    ) {
      let ref = references.get(value);
      if (!ref) {
        ref = _componentReference(value.$entity, value.$component);
        references.set(value, ref);
      }
      return ref;
    }
    if (Object.keys(value).length === 1 && typeof value.$entity === "string")
      return new Entity(value.$entity);
    return Object.fromEntries(
      Object.entries(value).map(([key, item]) => [key, hydrateReferences(item)]),
    );
  }
  return value;
}

type NativeComponent = ComponentRegistry[Extract<
  keyof ComponentSetRegistry,
  keyof ComponentRegistry
>];
const nativeClasses = new Map<Function, string>([
  [BuiltInComponents.Transform, "core:transform"],
  [BuiltInComponents.SpriteRenderer, "core:sprite_renderer"],
  [BuiltInComponents.MeshRenderer, "core:mesh_renderer"],
  [BuiltInComponents.Camera, "core:camera"],
  [BuiltInComponents.TextRenderer, "core:text_renderer"],
  [BuiltInComponents.AmbientLight, "core:ambient_light"],
  [BuiltInComponents.DirectionalLight, "core:directional_light"],
  [BuiltInComponents.PointLight, "core:point_light"],
]);
/** @internal */
export function _registerNativeComponent(ctor: Function, id: string): void {
  nativeClasses.set(ctor, id);
}
function _setComponentImpl(entity_id: string, component: NativeComponent | Component): void {
  if (!component || typeof component !== "object")
    throw new Error("setComponent requires a component class instance");
  if (component instanceof Component) {
    _send({
      type: "ComponentSet",
      entity_id,
      component_type: component.id,
      data: _serializeComponent(component),
    });
    return;
  }
  const component_type = nativeClasses.get(component.constructor);
  if (!component_type)
    throw new Error("setComponent requires a registered component class instance");
  const { id: _id, ...data } = component;
  _send({ type: "ComponentSet", entity_id, component_type, data });
}

function _getComponentImpl<K extends keyof ComponentRegistry>(
  entity_id: string,
  component_type: K,
): Pending<ComponentRegistry[K] | null>;
function _getComponentImpl<T extends Component>(
  entity_id: string,
  component_type: ComponentClass<T>,
): Pending<T | null>;
function _getComponentImpl(entity_id: string, selector: string | ComponentClass): Pending<any> {
  const component_type = typeof selector === "string" ? selector : _componentId(selector);
  return _pending(
    new Promise((resolve, reject) => {
      const request_id = nextReqId();
      _componentGetCallbacks.set(request_id, { resolve, reject });
      _send({ type: "ComponentGet", request_id, entity_id, component_type });
    }).then((data) => {
      if (data === null) return null;
      const hydrator = _componentHydrators[component_type];
      return (
        _hydrateComponent(entity_id, component_type) ??
        (hydrator ? hydrator(hydrateReferences(data)) : hydrateReferences(data))
      );
    }),
  );
}

/** A live entity in the scene. Wraps an entity ID and provides component access. */
export interface CloneOptions {
  enabled?: boolean;
  recursive?: boolean;
}

function snapshotComponent<K extends keyof ComponentRegistry>(
  id: string,
  kind: K,
): ComponentSnapshot<ComponentRegistry[K]> | null;
function snapshotComponent<T extends Component>(
  id: string,
  kind: ComponentClass<T>,
): ComponentSnapshot<T> | null;
function snapshotComponent(id: string, kind: any): any {
  return readComponent(id, kind);
}
const liveComponents = new Map<string, any>();
let componentTurn = -1;
const transforms = new Map<string, any>();
const references = new WeakMap<object, Component>();
function readComponent(entity_id: string, selector: string | ComponentClass): any {
  if (componentTurn !== _turn()) {
    componentTurn = _turn();
    liveComponents.clear();
  }
  const kind = typeof selector === "string" ? selector : _componentId(selector);
  if (typeof selector !== "string") {
    return _hydrateComponent(entity_id, kind);
  }
  if (kind === "core:entity") {
    const metadata = readMetadata(entity_id);
    return metadata ? { id: kind, enabled: metadata.enabled, active: metadata.active } : null;
  }
  if (kind === "core:world_transform") {
    const data = worldTransform(entity_id);
    return data ? immutable(data) : null;
  }
  const id = canonical(entity_id);
  const row = _readComponentRow(id, kind);
  if (!row) return null;
  const { data, instance_id: incarnation } = row;
  const key = id + "|" + kind + "|" + incarnation;
  const handles = kind === "core:transform" ? transforms : liveComponents;
  if (handles.has(key)) return handles.get(key);
  let last = data,
    verified = poseEpoch;
  const vectors = kind === "core:transform" ? new Map<PropertyKey, any>() : undefined;
  const read = () => {
    if (vectors && poseEpoch === verified) return last;
    const row = _readComponentRow(id, kind);
    if (!row || row.instance_id !== incarnation) throw new Error("Component handle is stale");
    verified = poseEpoch;
    last = row.data;
    return row.data;
  };
  const patch = (field: PropertyKey, value: any) => {
    if (kind === "core:transform") {
      const code = field === "position" ? 1 : field === "rotation" ? 2 : field === "scale" ? 3 : 0;
      if (code && _pose(id, code, value)) return;
    }
    _native("component_patch", { id, kind, data: { [field]: value } });
  };
  const target = _componentHydrators[kind]?.(hydrateReferences(data)) ?? {};
  const proxy = new Proxy(target, {
    get(target, field, receiver) {
      if (field === "toJSON") return () => ({ $entity: id, $component: kind });
      if (field === "id") return kind;
      if (field === "entity") return new Entity(id);
      const current = read();
      if (vectors?.has(field)) return vectors.get(field);
      if (Object.hasOwn(current, field)) {
        const view = liveValue(
          () => read()[field],
          (value) => patch(field, value),
          current[field],
        );
        vectors?.set(field, view);
        return view;
      }
      return Reflect.get(target, field, receiver);
    },
    set(_target, field, value) {
      read();
      patch(field, value);
      return true;
    },
  });
  if (handles.size >= 8192) handles.clear();
  handles.set(key, proxy);
  return proxy;
}

export class Entity {
  constructor(protected _entityId: string) {}
  get id(): string {
    return canonical(this._entityId);
  }
  toJSON(): { $entity: string } {
    return { $entity: this.id };
  }

  /** Add a case-sensitive tag. Duplicate additions are harmless; at most 32 tags per entity. */
  addTag(tag: string): this {
    validateTag(tag);
    const tags = this.getTags();
    if (!tags.includes(tag) && tags.length >= 32)
      throw new Error("An entity can have at most 32 tags");
    _send({ type: "EntityTagAdd", entity_id: this._entityId, tag });
    return this;
  }
  removeTag(tag: string): this {
    validateTag(tag);
    _send({ type: "EntityTagRemove", entity_id: this._entityId, tag });
    return this;
  }
  get exists(): boolean {
    return entityAlive(this._entityId);
  }
  get isPending(): boolean {
    return this.id.startsWith("pending:");
  }
  get name(): string | null {
    return readMetadata(this._entityId)?.name ?? null;
  }
  hasComponent(selector: keyof ComponentRegistry | ComponentClass): boolean {
    const kind = typeof selector === "string" ? selector : _componentId(selector);
    if (kind === "core:entity" || kind === "core:world_transform") return this.exists;
    return _readComponentRow(this.id, kind) !== null;
  }
  getTags(): readonly string[] {
    return Object.freeze([...(readMetadata(this._entityId)?.tags ?? [])]);
  }
  hasTag(tag: string): boolean {
    validateTag(tag);
    return readMetadata(this._entityId)?.tags.includes(tag) ?? false;
  }

  /** Clone components and descendants, remapping references within the clone. */
  clone(options: CloneOptions = {}): PendingEntity {
    return new PendingEntity({ entity_id: this._entityId, ...options });
  }
  setEnabled(enabled: boolean): this {
    _send({ type: "EntitySetEnabled", entity_id: this._entityId, enabled });
    return this;
  }
  getEnabled(): boolean {
    return readMetadata(this._entityId)?.enabled ?? false;
  }
  getActive(): boolean {
    return readMetadata(this._entityId)?.active ?? false;
  }
  /** Destroy this entity and all its components. Fire-and-forget. */
  destroy(): void {
    _send({ type: "EntityDestroy", entity_id: this._entityId });
  }

  /** Attach or replace a registered component instance. */
  setComponent(component: NativeComponent | Component): this {
    _setComponentImpl(this._entityId, component);
    return this;
  }

  /** Remove a component from this entity. Fire-and-forget. */
  removeComponent(selector: keyof ComponentRegistry | ComponentClass): this {
    const component_type = typeof selector === "string" ? selector : _componentId(selector);
    _send({ type: "ComponentRemove", entity_id: this._entityId, component_type });
    return this;
  }

  /** Read a live component handle; edits commit synchronously. */
  getComponent<K extends keyof ComponentRegistry>(
    kind: K,
  ): ComponentSnapshot<ComponentRegistry[K]> | null;
  getComponent<T extends Component>(kind: ComponentClass<T>): ComponentSnapshot<T> | null;
  getComponent(kind: keyof ComponentRegistry | ComponentClass): any {
    return readComponent(this._entityId, kind);
  }
  /** Compatibility request capturing native data immediately. */
  requestComponent<K extends keyof ComponentRegistry>(
    kind: K,
  ): Pending<ComponentRegistry[K] | null>;
  requestComponent<T extends Component>(kind: ComponentClass<T>): Pending<T | null>;
  requestComponent(kind: any): Pending<any> {
    return _getComponentImpl(this._entityId, kind);
  }
  /** Edit a detached draft; only changed fields are sent to the engine. The callback must be synchronous. */
  editComponent<K extends keyof ComponentSetRegistry & keyof ComponentRegistry>(
    kind: K,
    edit: (draft: ComponentRegistry[K]) => void,
  ): this;
  editComponent<T extends Component>(kind: ComponentClass<T>, edit: (draft: T) => void): this;
  editComponent(kind: any, edit: (draft: any) => unknown): this {
    const id = typeof kind === "string" ? kind : _componentId(kind);
    const raw = _readComponentRow(this.id, id)?.data;
    if (!raw) throw new Error(`Entity has no component '${id}'`);
    if (kind === "core:transform") {
      // These three fixed-size arrays contain numbers only. Keep the draft detached,
      // including when the callback reads or writes another entity synchronously.
      const pose = new BuiltInComponents.Transform({
        position: [...raw.position] as [number, number, number],
        rotation: [...raw.rotation] as [number, number, number, number],
        scale: [...raw.scale] as [number, number, number],
      });
      const result = edit(pose);
      if (result && typeof (result as any).then === "function")
        throw new Error("Component edits must be synchronous");
      const data: Record<string, unknown> = {};
      for (const field of ["position", "rotation", "scale"] as const) {
        const value = pose[field];
        if (
          !Array.isArray(value) ||
          value.length !== raw[field].length ||
          !raw[field].every((n: number, i: number) => value[i] === n)
        )
          data[field] = value ?? null;
      }
      const keys = Object.keys(data);
      if (keys.length === 1) {
        const k = keys[0]!;
        if (_pose(this._entityId, k === "position" ? 1 : k === "rotation" ? 2 : 3, data[k]))
          return this;
      }
      if (keys.length)
        _send({ type: "ComponentPatch", entity_id: this._entityId, component_type: id, data });
      return this;
    }
    if (typeof kind !== "string") {
      const data = _editComponentDraft(kind, raw, edit);
      const keys = Object.keys(data);
      if (keys.length === 1 && _patchScalar(this.id, kind, keys[0]!, data[keys[0]!])) return this;
      if (keys.length)
        _send({ type: "ComponentPatch", entity_id: this._entityId, component_type: id, data });
      return this;
    }
    const draft = _componentHydrators[id]?.(JSON.parse(JSON.stringify(raw)));
    if (!draft) throw new Error(`Component '${id}' is read-only`);
    const serialize = () => JSON.parse(JSON.stringify(draft));
    const before = serialize();
    const result = edit(draft);
    if (result && typeof (result as any).then === "function")
      throw new Error("Component edits must be synchronous");
    const after = serialize();
    delete before.id;
    delete after.id;
    const data: Record<string, unknown> = {};
    for (const key of new Set([...Object.keys(before), ...Object.keys(after)]))
      if (before[key] !== after[key] && JSON.stringify(before[key]) !== JSON.stringify(after[key]))
        data[key] = after[key] ?? null;
    const keys = Object.keys(data);
    if (keys.length)
      _send({ type: "ComponentPatch", entity_id: this._entityId, component_type: id, data });
    return this;
  }
  /** Replace just the rotation, preserving position and scale from other commands. */
  setEulerDegrees(x: number, y: number, z: number): this {
    const rotation = new BuiltInComponents.Transform().setEulerDegrees(x, y, z).rotation;
    if (_pose(this._entityId, 2, rotation)) return this;
    _send({
      type: "ComponentPatch",
      entity_id: this._entityId,
      component_type: "core:transform",
      data: { rotation },
    });
    return this;
  }

  /**
   * Convenience: update the `position` field of this entity's `core:transform`
   * while preserving existing rotation and scale.
   */
  move(position: [number, number, number]): this {
    if (!_pose(this._entityId, 0, position))
      _send({ type: "EntityMove", entity_id: this._entityId, position });
    return this;
  }

  /**
   * Attach this entity to a parent. Pass `null` to detach from the current
   * parent. Fire-and-forget.
   *
   * Transform components are interpreted as *local* — i.e. relative to the
   * parent's world-space transform. If the entity has no parent its local
   * transform equals its world-space transform.
   */
  setParent(parent: EntityReference | string | null): this {
    const parent_id =
      parent === null ? null : typeof parent === "string" ? parent : parent.toJSON().$entity;
    _send({ type: "EntitySetParent", entity_id: this._entityId, parent_id });
    return this;
  }

  requestParent(): Pending<Entity | null> {
    return _pending(
      new Promise((resolve, reject) => {
        const request_id = nextReqId();
        _entityParentCallbacks.set(request_id, {
          resolve: (id) => resolve(id ? new Entity(id) : null),
          reject,
        });
        _send({ type: "EntityGetParent", request_id, entity_id: this._entityId });
      }),
    );
  }
  requestChildren(): Pending<Entity[]> {
    return _pending(
      new Promise((resolve, reject) => {
        const request_id = nextReqId();
        _entityChildrenCallbacks.set(request_id, {
          resolve: (ids) => resolve(ids.map((id) => new Entity(id))),
          reject,
        });
        _send({ type: "EntityGetChildren", request_id, entity_id: this._entityId });
      }),
    );
  }
  getParent(): Entity | null {
    const id = readMetadata(this._entityId)?.parent;
    return id ? new Entity(id) : null;
  }
  getChildren(): readonly Entity[] {
    return Object.freeze(
      (readMetadata(this._entityId)?.children ?? []).map((id) => new Entity(id)),
    );
  }
}

/** An immediately created entity with a compatibility get() result. */
export class PendingEntity extends Entity {
  private result?: Promise<Entity>;

  constructor(clone?: CloneOptions & { entity_id: string }) {
    const request_id = nextReqId();
    const response = _requestNow(
      clone ? { type: "EntityClone", request_id, ...clone } : { type: "EntityCreate", request_id },
    );
    super(response.entity_id);
  }

  override get id(): string {
    return canonical(this._entityId);
  }

  get(): Promise<Entity> {
    return (this.result ??= Promise.resolve(new Entity(this.id)));
  }
}

/** Ordered position updates for a fixed set of entity handles. */
export class PositionBatch {
  readonly #bytes: Uint8Array;
  readonly #values: Float32Array;
  constructor(entities: readonly Entity[]) {
    if (entities.length > 65536) throw new RangeError("At most 65536 positions per batch");
    this.#bytes = new Uint8Array(entities.length * 20);
    const ids = new Uint32Array(this.#bytes.buffer);
    this.#values = new Float32Array(this.#bytes.buffer);
    for (let i = 0; i < entities.length; i++) {
      const id = entities[i]!.id;
      if (!/^\d+:\d+$/.test(id)) throw new Error("Expected a resolved entity handle");
      const [index, generation] = id.split(":").map(Number);
      if (index! > 0xffffffff || generation! > 0xffffffff) throw new Error("Invalid entity handle");
      ids[i * 5] = index!;
      ids[i * 5 + 1] = generation!;
      this.#values[i * 5 + 2] = NaN;
    }
  }
  get length(): number {
    return this.#bytes.length / 20;
  }
  /** Set a local position. Changes are visible to the engine on commit. */
  set(index: number, x: number, y: number, z: number): this {
    if (!Number.isInteger(index) || index < 0 || index >= this.length)
      throw new RangeError("Invalid position index");
    const i = index * 5;
    this.#values[i + 2] = x;
    this.#values[i + 3] = y;
    this.#values[i + 4] = z;
    return this;
  }
  /** Validate and apply all rows in order. The buffer can then be reused. */
  commit(): void {
    if (this.length) _submitPositions(this.#bytes);
  }
}

/** Entity and component management. */
export class LoadedScene {
  readonly path: string;
  readonly loadTime: number;
  readonly entityCount: number;
  private readonly byName: Map<string, Entity>;
  private readonly all: Entity[];
  constructor(data: LoadedSceneData) {
    this.path = data.path ?? "";
    this.loadTime = data.load_time;
    this.all = data.entity_ids.map((id) => new Entity(id));
    this.entityCount = this.all.length;
    this.byName = new Map(
      Object.entries(data.script_ids).map(([name, id]) => [name, new Entity(id)]),
    );
  }
  /** Look up a scene-local script ID. Throws if it was not authored in this scene. */
  get(scriptId: string): Entity {
    const entity = this.byName.get(scriptId);
    if (!entity) throw new Error(`Unknown scene script ID '${scriptId}'`);
    return entity;
  }
  entities(): Entity[] {
    return [...this.all];
  }
}

/** One independent prefab hierarchy with fresh entity IDs and local named references. */
export class PrefabInstance extends LoadedScene {
  get root(): Entity {
    return this.entities()[0]!;
  }
}

export const Prefab = {
  /** Spawn an authored prefab immediately. No prefab code runs during discovery. */
  spawn(path: string): PrefabInstance {
    const response = _requestNow({ type: "PrefabSpawn", request_id: nextReqId(), path });
    return new PrefabInstance(response.scene);
  },
};

export interface TagQuery {
  all?: readonly string[];
  any?: readonly string[];
  none?: readonly string[];
  includeDisabled?: boolean;
}
function validateTag(tag: string): void {
  if (
    typeof tag !== "string" ||
    !tag.trim() ||
    new TextEncoder().encode(tag).length > 128 ||
    /[\p{Cc}]/u.test(tag)
  )
    throw new Error("Tags must contain 1–128 UTF-8 bytes and no control characters");
}

export const Scene = {
  /** Compile a reusable numeric query. read() captures a detached batch, commit() writes it once. */
  createQuery,
  /** Reusable movement buffer. Initialize every row before the first commit. */
  positionBatch(entities: readonly Entity[]): PositionBatch {
    return new PositionBatch(entities);
  },
  get revision(): number {
    return sceneRevision();
  },
  snapshot(): SceneSnapshot {
    return new SceneSnapshot();
  },
  find(id: string): Entity | null {
    return entityAlive(id) ? new Entity(canonical(id)) : null;
  },
  findByTag(tag: string, options: { includeDisabled?: boolean } = {}): readonly Entity[] {
    return Scene.findByTags({ all: [tag], ...options });
  },
  findByTags(query: TagQuery): readonly Entity[] {
    for (const tags of [query.all, query.any, query.none]) {
      if (tags && (tags.length > 32 || new Set(tags).size !== tags.length))
        throw new Error("Tag filters accept at most 32 unique tags");
      tags?.forEach(validateTag);
    }
    return Object.freeze(queryTagIds(query).map((id) => new Entity(id)));
  },

  /** The optional core startup scene, already live before init. */
  initialScene(): LoadedScene | null {
    return _startupScene.data ? new LoadedScene(_startupScene.data) : null;
  },
  /** Instantiate an ordinary mod scene immediately. */
  loadScene(path: string): LoadedScene {
    const response = _requestNow({ type: "SceneLoad", request_id: nextReqId(), path });
    return new LoadedScene(response.scene);
  },
  /** Embed an entity or opaque entity ID in any component field. */
  ref(target: EntityReference | string): EntityRef {
    return new EntityRef(target);
  },
  /** Create a new entity and return it. */
  createEntity(): PendingEntity {
    return new PendingEntity();
  },

  /** Destroy an entity and all its components. Fire-and-forget. */
  destroyEntity(entity_id: string): void {
    _send({ type: "EntityDestroy", entity_id });
  },

  /** Return all living entities. */
  listEntities(): readonly Entity[] {
    return Object.freeze(listEntityIds().map((id) => new Entity(id)));
  },

  /** Remove a component from an entity. Fire-and-forget. */
  removeComponent(entity_id: string, selector: keyof ComponentRegistry | ComponentClass): void {
    const component_type = typeof selector === "string" ? selector : _componentId(selector);
    _send({ type: "ComponentRemove", entity_id, component_type });
  },

  /** Get a component's data by entity ID. Returns `null` if the component is not set. */
  getComponent: snapshotComponent,
  requestComponent: _getComponentImpl,

  query(
    selectors: readonly (keyof ComponentRegistry | ComponentClass)[],
  ): readonly { entity: Entity; components: Readonly<Record<string, any>> }[] {
    const kinds = selectors.map((selector) =>
      typeof selector === "string" ? selector : _componentId(selector),
    );
    const make = (id: string) =>
      Object.freeze({
        entity: new Entity(id),
        components: Object.freeze(
          Object.fromEntries(
            selectors.map((selector, i) => [kinds[i], readComponent(id, selector)]),
          ),
        ),
      });
    if (kinds.length && selectors.every((s) => typeof s !== "string" || s === "core:transform"))
      return liveQuery(kinds, make);
    return Object.freeze(queryEntityIds(kinds).map(make));
  },

  /** Query all entities that have every listed component type. */
  requestQuery(
    selectors: readonly (keyof ComponentRegistry | ComponentClass)[],
  ): Pending<QueryResult<Entity>[]> {
    const component_types = selectors.map((selector) =>
      typeof selector === "string" ? selector : _componentId(selector),
    );
    return _pending(
      new Promise((resolve, reject) => {
        const request_id = nextReqId();
        _componentQueryCallbacks.set(request_id, {
          resolve: (results) =>
            resolve(
              results.map((r) => ({
                entity: new Entity(r.entity_id),
                components: Object.fromEntries(
                  Object.entries(r.components).map(([k, v]) => {
                    const hydrator = _componentHydrators[k];
                    return [
                      k,
                      _hydrateComponent(r.entity_id, k) ??
                        (hydrator ? hydrator(hydrateReferences(v)) : hydrateReferences(v)),
                    ];
                  }),
                ),
              })),
            ),
          reject,
        });
        _send({ type: "ComponentQuery", request_id, component_types });
      }),
    );
  },

  /**
   * Convenience: create an entity and attach `core:transform` + `core:sprite_renderer`.
   * The sprite becomes visible as soon as both components are set.
   */
  spawnSprite(
    texture: string,
    shader: string,
    position: [number, number, number],
    scale: [number, number, number] = [1, 1, 1],
  ): PendingEntity {
    return Scene.createEntity()
      .setComponent(new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale }))
      .setComponent(new BuiltInComponents.SpriteRenderer({ texture, shader }));
  },

  /**
   * Convenience: create an entity and attach `core:transform` + `core:text_renderer`.
   * The text becomes visible as soon as both components are set.
   */
  spawnText(
    text: string,
    position: [number, number, number],
    options: {
      shader: string;
      font: string;
      font_size?: number;
      color?: [number, number, number, number];
    },
  ): PendingEntity {
    return Scene.createEntity()
      .setComponent(
        new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale: [1, 1, 1] }),
      )
      .setComponent(
        new BuiltInComponents.TextRenderer({
          text,
          shader: options.shader,
          font: options.font,
          font_size: options.font_size ?? 24,
          color: options.color ?? [1, 1, 1, 1],
        }),
      );
  },

  /**
   * Convenience: create an entity and attach `core:transform` + `core:mesh_renderer`.
   * The mesh becomes visible as soon as both components are set.
   */
  spawnMesh(
    mesh: string,
    shader: string,
    position: [number, number, number],
    options: {
      texture?: string | null;
      scene?: string | null;
      scale?: [number, number, number];
    } = {},
  ): PendingEntity {
    return Scene.createEntity()
      .setComponent(
        new BuiltInComponents.Transform({
          position,
          rotation: [0, 0, 0, 1],
          scale: options.scale ?? [1, 1, 1],
        }),
      )
      .setComponent(
        new BuiltInComponents.MeshRenderer({
          mesh,
          shader,
          texture: options.texture ?? null,
          scene: options.scene ?? null,
        }),
      );
  },

  /**
   * Convenience: move an entity by updating the `position` field of its `core:transform`
   * while preserving existing rotation and scale.
   */
  moveEntity(entity_id: string, position: [number, number, number]): void {
    if (!_pose(entity_id, 0, position)) _send({ type: "EntityMove", entity_id, position });
  },

  /**
   * Attach `entity_id` to `parent_id`. Pass `null` as `parent_id` to detach.
   * Fire-and-forget.
   */
  setParent(entity_id: string, parent_id: string | null): void {
    _send({ type: "EntitySetParent", entity_id, parent_id });
  },

  /** Return the parent entity ID, or `null` if the entity has no parent. */
  getParent(entity_id: string): string | null {
    return readMetadata(entity_id)?.parent ?? null;
  },

  getChildren(entity_id: string): readonly string[] {
    return [...(readMetadata(entity_id)?.children ?? [])];
  },

  /**
   * Convenience: create an entity and attach `core:ambient_light`.
   * Multiple ambient lights are additive.
   */
  addAmbientLight(
    color: [number, number, number] = [1, 1, 1],
    intensity: number = 0.1,
  ): PendingEntity {
    const entity = Scene.createEntity();
    entity.setComponent(new BuiltInComponents.AmbientLight({ color, intensity }));
    return entity;
  },

  /**
   * Convenience: create an entity and attach `core:directional_light`.
   * @param direction Normalised direction the light travels towards (world space).
   */
  addDirectionalLight(
    direction: [number, number, number],
    color: [number, number, number] = [1, 1, 1],
    intensity: number = 1.0,
  ): PendingEntity {
    const entity = Scene.createEntity();
    entity.setComponent(new BuiltInComponents.DirectionalLight({ direction, color, intensity }));
    return entity;
  },

  /**
   * Convenience: create an entity with `core:transform` + `core:point_light`.
   * The light is emitted from `position` in all directions.
   */
  addPointLight(
    position: [number, number, number],
    color: [number, number, number] = [1, 1, 1],
    intensity: number = 1.0,
    range: number = 10,
  ): PendingEntity {
    const entity = Scene.createEntity();
    entity.setComponent(
      new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale: [1, 1, 1] }),
    );
    entity.setComponent(new BuiltInComponents.PointLight({ color, intensity, range }));
    return entity;
  },
};
