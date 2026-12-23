import { hostComponent, scriptFields } from "../host-fields.ts";
import {
  _pose,
  _submitPositions,
  _setMeshGeometry,
  _setColliderGeometry,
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
  immutable,
  listEntityIds,
  queryEntityIds,
  queryTagIds,
  readMetadata,
  entityAlive,
  sceneRevision,
  SceneSnapshot,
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
  type ComponentData,
} from "../component.ts";
import { _startupScene } from "../shared.ts";
import type { NativeComponentData, QueryResult } from "../types.ts";
import { EntityRef, type EntityReference, type ComponentValue } from "../references.ts";
import { _send, nextReqId, type LoadedSceneData } from "../shared.ts";

export namespace BuiltInComponents {
  export const TRANSFORM_ID = "core:transform";
  export const SPRITE_RENDERER_ID = "core:sprite_renderer";
  export const TEXT_RENDERER_ID = "core:text_renderer";
  export const CAMERA_ID = "core:camera";

  /** Transform component. Returned by `getComponent("core:transform")` as a live handle. */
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

    /** @deprecated Use .position[0] directly. */
    getX(): number {
      return this.position[0];
    }
    /** @deprecated Use .position[0] directly. */
    setX(x: number): this {
      this.position[0] = x;
      return this;
    }
    addX(x: number): this {
      this.position[0] += x;
      return this;
    }
    /** @deprecated Use .position[1] directly. */
    getY(): number {
      return this.position[1];
    }
    /** @deprecated Use .position[1] directly. */
    setY(y: number): this {
      this.position[1] = y;
      return this;
    }
    addY(y: number): this {
      this.position[1] += y;
      return this;
    }
    /** @deprecated Use .position[2] directly. */
    getZ(): number {
      return this.position[2];
    }
    /** @deprecated Use .position[2] directly. */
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

    /** @deprecated Use .scale[0] directly. */
    getScaleX(): number {
      return this.scale[0];
    }
    /** @deprecated Use .scale[0] directly. */
    setScaleX(x: number): this {
      this.scale[0] = x;
      return this;
    }
    /** @deprecated Use .scale[1] directly. */
    getScaleY(): number {
      return this.scale[1];
    }
    /** @deprecated Use .scale[1] directly. */
    setScaleY(y: number): this {
      this.scale[1] = y;
      return this;
    }
    /** @deprecated Use .scale[2] directly. */
    getScaleZ(): number {
      return this.scale[2];
    }
    /** @deprecated Use .scale[2] directly. */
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
  export const SPOT_LIGHT_ID = "core:spot_light";
  export const LIGHT_VOLUME_ID = "core:light_volume";
  export const SCREEN_PANEL_ID = "core:screen_panel";
  export type LightMode = "realtime" | "mixed" | "baked";
  export type LightOptions = {
    color?: [number, number, number];
    intensity?: number;
    range?: number;
    mode?: LightMode;
    /** Request a live shadow map for direct lighting. Defaults to false. */
    shadows?: boolean;
    /** Scattering strength for the screen camera, default 0. */
    scattering?: number;
  };
  export type SpotLightOptions = LightOptions & { innerDegrees?: number; outerDegrees?: number };
  export const POINT_LIGHT_ID = "core:point_light";

  /** A feed replaces the ordinary material texture only while its camera is available. */
  export type ViewOptions = {
    cameraFeed?: string | null;
    visibility?: "both" | "main" | "camera";
  };
  /** SpriteRenderer component. Returned by `getComponent("core:sprite_renderer")` as a live handle. */
  export class SpriteRenderer implements NativeComponentData {
    readonly id = SPRITE_RENDERER_ID;
    texture: string;
    /** VFS path to a WGSL shader that satisfies the engine shader contract. */
    shader: string;

    cameraFeed: string | null;
    visibility: NonNullable<ViewOptions["visibility"]>;
    constructor(init: ViewOptions & { texture?: string; shader: string }) {
      this.cameraFeed = init.cameraFeed ?? null;
      this.visibility = init.visibility ?? "both";
      this.texture = init.texture ?? "";
      this.shader = init.shader;
    }

    /** @deprecated Use .texture directly. */
    getTexture(): string {
      return this.texture;
    }
    /** @deprecated Use .texture directly. */
    setTexture(texture: string): this {
      this.texture = texture;
      return this;
    }
    /** @deprecated Use .shader directly. */
    getShader(): string {
      return this.shader;
    }
    /** @deprecated Use .shader directly. */
    setShader(shader: string): this {
      this.shader = shader;
      return this;
    }
  }

  /** Each vertex is [x, y, z, u, v, nx, ny, nz]. Indices are zero-based. */
  export type MeshGeometry = {
    vertices: [number, number, number, number, number, number, number, number][];
    indices: number[];
    doubleSided?: boolean;
  };

  /**
   * MeshRenderer component. Renders a mesh file or inline indexed geometry.
   *
   * Supported mesh formats (detected by file extension):
   * - `.json`        — `{"vertices":[[x,y,z,u,v],...], "indices":[...]}`
   * - `.obj`         — Wavefront OBJ (materials ignored)
   * - `.glb`/`.gltf` — self-contained static glTF 2.0 scenes with per-primitive base colors
   */
  export class MeshRenderer implements NativeComponentData {
    readonly id = MESH_RENDERER_ID;
    /** Mark fixed geometry as a shadow caster for offline lighting builds. */
    bakeOccluder: boolean;
    /** Cast opaque shadows for lights with live shadow maps. */
    castShadows: boolean;
    /** VFS mesh used when geometry is absent. */
    mesh: string;
    /** Local indexed triangles, for small procedural objects. */
    geometry?: MeshGeometry;
    /** Optional vec4f at location 7 for instanced shaders. Defaults to zero. */
    instanceData?: [number, number, number, number];
    /** VFS path to a WGSL shader that satisfies the engine shader contract. */
    shader: string;
    /** Optional name of a scene in a glTF asset. */
    scene: string | null;
    /** Optional override for the model's base-color textures. */
    texture: string | null;
    cameraFeed: string | null;
    visibility: NonNullable<ViewOptions["visibility"]>;

    constructor(
      init: ViewOptions & {
        mesh?: string;
        geometry?: MeshGeometry;
        instanceData?: [number, number, number, number];
        bakeOccluder?: boolean;
        castShadows?: boolean;
        shader: string;
        texture?: string | null;
        scene?: string | null;
      },
    ) {
      this.mesh = init.mesh ?? "";
      if (init.geometry) this.geometry = init.geometry;
      if (init.instanceData) this.instanceData = init.instanceData;
      this.cameraFeed = init.cameraFeed ?? null;
      this.visibility = init.visibility ?? "both";
      this.bakeOccluder = init.bakeOccluder ?? false;
      this.castShadows = init.castShadows ?? false;
      this.scene = init.scene ?? null;
      this.shader = init.shader;
      this.texture = init.texture ?? null;
    }

    /** @deprecated Use .scene directly. */
    getScene(): string | null {
      return this.scene;
    }
    /** @deprecated Use .scene directly. */
    setScene(scene: string | null): this {
      this.scene = scene;
      return this;
    }
    /** @deprecated Use .mesh directly. */
    getMesh(): string {
      return this.mesh;
    }
    /** @deprecated Use .mesh directly. */
    setMesh(mesh: string): this {
      this.mesh = mesh;
      return this;
    }
    /** @deprecated Use .shader directly. */
    getShader(): string {
      return this.shader;
    }
    /** @deprecated Use .shader directly. */
    setShader(shader: string): this {
      this.shader = shader;
      return this;
    }
    /** @deprecated Use .texture directly. */
    getTexture(): string | null {
      return this.texture;
    }
    /** @deprecated Use .texture directly. */
    setTexture(texture: string | null): this {
      this.texture = texture;
      return this;
    }
  }

  export type CameraTarget = {
    /** Match a mesh or sprite's cameraFeed in this scene. */
    name: string;
    /** Render target width and height in pixels. */
    size: [number, number];
    /** Planar aperture width and height in world units. Local +Z faces the viewer. */
    mirror?: [number, number];
  };

  /** Shared by all planar glass in the main view. Independent of named camera targets. */
  export type ReflectionSettings = {
    quality?: "off" | "low" | "balanced" | "high";
    /** Nearest point of a pane to the viewer, in world units. */
    maxDistance?: number;
    /** Maximum range for reflected objects, in world units. */
    sceneDistance?: number;
    /** Maximum update frequency per plane. */
    maxHz?: number;
    /** Hard limits across the whole rendered frame. */
    maxPasses?: number;
    maxPixels?: number;
    maxTriangles?: number;
    /** Before instancing. */
    maxDraws?: number;
  };

  /**
   * Camera component.  Attach to any entity together with `core:transform` to
   * make it usable as a scene camera.  Call `Engine.setMainCamera(entity.id)`
   * to activate it.
   *
   * The camera looks in the **-Z** direction of its local frame.
   * Position and orientation are derived from the entity's `core:transform`.
   */
  export type VolumetricQuality = "off" | "low" | "balanced" | "high";
  /** A feathered region in world space with linear color and extinction per metre. */
  export type MistVolume = {
    min: [number, number, number];
    max: [number, number, number];
    color: [number, number, number];
    density: number;
  };
  export type CameraOptions = {
    volumetrics?: VolumetricQuality;
    mist?: MistVolume[];
    target?: CameraTarget | null;
    reflections?: ReflectionSettings | null;
    fovyDegrees?: number;
    znear?: number;
    zfar?: number;
    postShader?: string | null;
    postParams?: [number, number, number, number, number, number, number, number];
    msaa?: 1 | 4;
  };
  export class Camera implements NativeComponentData {
    readonly id = CAMERA_ID;
    /** Optional live texture, independent of the screen camera. */
    target: CameraTarget | null;
    /** Planar materials use balanced defaults when this is null. */
    reflections: ReflectionSettings | null;
    volumetrics: VolumetricQuality;
    mist: MistVolume[];
    /** Vertical field-of-view in **degrees**. Default: `45`. */
    fovyDegrees: number;
    /** Near clip plane distance. Default: `0.1`. */
    znear: number;
    /** Far clip plane distance. Default: `1000`. */
    zfar: number;

    /** VFS path to a camera WGSL function, or null to bypass. */
    postShader: string | null;
    /** Two vec4s for the camera shader. Assign the full tuple to update a live camera. */
    postParams: NonNullable<CameraOptions["postParams"]>;
    /** Resolve 4× MSAA before the camera shader. */
    msaa: 1 | 4;
    constructor(init: CameraOptions = {}) {
      this.target = init.target ?? null;
      this.reflections = init.reflections ?? null;
      this.volumetrics = init.volumetrics ?? "off";
      this.mist = init.mist ?? [];
      this.postShader = init.postShader ?? null;
      this.postParams = init.postParams ?? [0, 0, 0, 0, 0, 0, 0, 0];
      this.msaa = init.msaa ?? 1;
      this.fovyDegrees = init.fovyDegrees ?? 45;
      this.znear = init.znear ?? 0.1;
      this.zfar = init.zfar ?? 1000;
    }

    /** @deprecated Use .fovyDegrees directly. */
    getFov(): number {
      return this.fovyDegrees;
    }
    /** @deprecated Use .fovyDegrees directly. */
    setFov(degrees: number): this {
      this.fovyDegrees = degrees;
      return this;
    }
    /** @deprecated Use .znear directly. */
    getZNear(): number {
      return this.znear;
    }
    /** @deprecated Use .znear directly. */
    setZNear(v: number): this {
      this.znear = v;
      return this;
    }
    /** @deprecated Use .zfar directly. */
    getZFar(): number {
      return this.zfar;
    }
    /** @deprecated Use .zfar directly. */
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
    fontSize: number;
    /** RGBA colour, each channel in `[0.0, 1.0]`. Defaults to opaque white. */
    color: [number, number, number, number];

    constructor(init: {
      text?: string;
      font: string;
      shader: string;
      fontSize?: number;
      color?: [number, number, number, number];
    }) {
      this.text = init.text ?? "";
      this.font = init.font;
      this.shader = init.shader;
      this.fontSize = init.fontSize ?? 24;
      this.color = init.color ?? [1, 1, 1, 1];
    }

    /** @deprecated Use .text directly. */
    getText(): string {
      return this.text;
    }
    /** @deprecated Use .text directly. */
    setText(text: string): this {
      this.text = text;
      return this;
    }
    /** @deprecated Use .font directly. */
    getFont(): string {
      return this.font;
    }
    /** @deprecated Use .font directly. */
    setFont(font: string): this {
      this.font = font;
      return this;
    }
    /** @deprecated Use .fontSize directly. */
    getFontSize(): number {
      return this.fontSize;
    }
    /** @deprecated Use .fontSize directly. */
    setFontSize(size: number): this {
      this.fontSize = size;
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
    /** @deprecated Use .intensity directly. */
    getIntensity(): number {
      return this.intensity;
    }
    /** @deprecated Use .intensity directly. */
    setIntensity(v: number): this {
      this.intensity = v;
      return this;
    }
  }

  /** DirectionalLight component. Simulates an infinitely distant light source (e.g. the sun). */
  export class DirectionalLight implements NativeComponentData {
    readonly id = DIRECTIONAL_LIGHT_ID;
    /** Normalised direction towards the light source (world space). */
    direction: [number, number, number];
    /** RGB colour, each channel in `[0.0, 1.0]`. Defaults to white. */
    color: [number, number, number];
    /** Multiplier for the colour. Defaults to `1.0`. */
    intensity: number;
    /** Live shadows in a box centered on the light transform. Costs one shadow face. */
    shadows: boolean;
    /** Half-width of the orthographic shadow volume in world units. Defaults to 10. */
    shadowRadius: number;

    constructor(
      init: {
        direction?: [number, number, number];
        color?: [number, number, number];
        intensity?: number;
        shadows?: boolean;
        shadowRadius?: number;
      } = {},
    ) {
      this.direction = init.direction ?? [0, -1, 0];
      this.color = init.color ?? [1, 1, 1];
      this.intensity = init.intensity ?? 1.0;
      this.shadows = init.shadows ?? false;
      this.shadowRadius = init.shadowRadius ?? 10;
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
    /** @deprecated Use .intensity directly. */
    getIntensity(): number {
      return this.intensity;
    }
    /** @deprecated Use .intensity directly. */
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

    mode: LightMode;
    shadows: boolean;
    scattering: number;
    constructor(init: LightOptions = {}) {
      this.mode = init.mode ?? "realtime";
      this.shadows = init.shadows ?? false;
      this.scattering = init.scattering ?? 0;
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
    /** @deprecated Use .intensity directly. */
    getIntensity(): number {
      return this.intensity;
    }
    /** @deprecated Use .intensity directly. */
    setIntensity(v: number): this {
      this.intensity = v;
      return this;
    }
    /** @deprecated Use .range directly. */
    getRange(): number {
      return this.range;
    }
    /** @deprecated Use .range directly. */
    setRange(v: number): this {
      this.range = v;
      return this;
    }
  }

  export type ScreenPanelOptions = {
    /** Positive pixels per local unit draw this subtree into the mesh or
     * sprite on the same entity. Zero keeps ordinary screen layout. */
    surfaceScale?: number;
    anchor?: [number, number];
    offset?: [number, number];
    size?: [number, number];
    text?: string;
    color?: [number, number, number, number];
    background?: [number, number, number, number];
    border?: [number, number, number, number];
    borderWidth?: number;
    /** Rounded fill and inside border, in virtual units. */
    cornerRadius?: number;
    /** Open polylines in normalized panel coordinates. Uses color and strokeWidth. */
    paths?: [number, number][][];
    /** Fill each path as a convex polygon. Clockwise in screen coordinates. */
    fillPaths?: boolean;
    strokeWidth?: number;
    /** Inscribe a circular fill and border in the panel. Layout stays rectangular. */
    circle?: boolean;
    padding?: number;
    fontSize?: number;
    /** VFS path to a TTF or OTF. Defaults to the host typeface. */
    font?: string;
    letterSpacing?: number;
    /** Optional right edge colour for a horizontal gradient. */
    backgroundEnd?: [number, number, number, number];
    monospace?: boolean;
    align?: "left" | "center" | "right";
    order?: number;
  };
  /** Passive 2D text, line art, circles and rectangles, in a 720-unit-high viewport. Parent
   * directly to another panel for local coordinates, clipping and stacking. */
  export class ScreenPanel implements NativeComponentData {
    readonly id = SCREEN_PANEL_ID;
    surfaceScale: number;
    anchor: [number, number];
    offset: [number, number];
    size: [number, number];
    text: string;
    color: [number, number, number, number];
    background: [number, number, number, number];
    border: [number, number, number, number];
    borderWidth: number;
    circle: boolean;
    cornerRadius: number;
    paths?: [number, number][][];
    fillPaths: boolean;
    strokeWidth: number;
    padding: number;
    fontSize: number;
    font: string;
    letterSpacing: number;
    backgroundEnd?: [number, number, number, number];
    monospace: boolean;
    align: "left" | "center" | "right";
    order: number;
    constructor(init: ScreenPanelOptions = {}) {
      this.surfaceScale = init.surfaceScale ?? 0;
      this.anchor = init.anchor ?? [0, 0];
      this.offset = init.offset ?? [0, 0];
      this.size = init.size ?? [240, 44];
      this.text = init.text ?? "";
      this.color = init.color ?? [1, 1, 1, 1];
      this.background = init.background ?? [0, 0, 0, 0];
      this.border = init.border ?? [1, 1, 1, 1];
      this.borderWidth = init.borderWidth ?? 0;
      this.circle = init.circle ?? false;
      this.cornerRadius = init.cornerRadius ?? 0;
      if (init.paths) this.paths = init.paths;
      this.fillPaths = init.fillPaths ?? false;
      this.strokeWidth = init.strokeWidth ?? 1;
      this.padding = init.padding ?? 8;
      this.fontSize = init.fontSize ?? 18;
      this.font = init.font ?? "";
      this.letterSpacing = init.letterSpacing ?? 0;
      if (init.backgroundEnd) this.backgroundEnd = init.backgroundEnd;
      this.monospace = init.monospace ?? false;
      this.align = init.align ?? "left";
      this.order = Math.trunc(init.order ?? 0);
    }
  }

  export type LightVolumeOptions = {
    asset?: string;
    size?: [number, number, number];
    spacing?: number;
    indirect?: number;
    gain?: number;
  };
  /** One world-space directional lighting grid. Only gain and the selected
   * asset can change without running the editor or CLI baker again. */
  export class LightVolume implements NativeComponentData {
    readonly id = LIGHT_VOLUME_ID;
    asset: string;
    size: [number, number, number];
    spacing: number;
    indirect: number;
    gain: number;
    constructor(init: LightVolumeOptions = {}) {
      this.asset = init.asset ?? "";
      this.size = init.size ?? [16, 8, 16];
      this.spacing = init.spacing ?? 0.5;
      this.indirect = init.indirect ?? 0.35;
      this.gain = init.gain ?? 1;
    }
  }

  /** A local −Z cone. Both angles are half-angles in degrees. */
  export class SpotLight implements NativeComponentData {
    readonly id = SPOT_LIGHT_ID;
    color: [number, number, number];
    intensity: number;
    range: number;
    mode: LightMode;
    shadows: boolean;
    scattering: number;
    innerDegrees: number;
    outerDegrees: number;
    constructor(init: SpotLightOptions = {}) {
      this.color = init.color ?? [1, 1, 1];
      this.intensity = init.intensity ?? 1;
      this.range = init.range ?? 10;
      this.mode = init.mode ?? "realtime";
      this.shadows = init.shadows ?? false;
      this.scattering = init.scattering ?? 0;
      this.outerDegrees = init.outerDegrees ?? 28;
      this.innerDegrees = init.innerDegrees ?? Math.min(18, this.outerDegrees);
    }
    setColor(r: number, g: number, b: number): this {
      this.color = [r, g, b];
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
  [BuiltInComponents.SPOT_LIGHT_ID]: BuiltInComponents.SpotLight;
  [BuiltInComponents.LIGHT_VOLUME_ID]: BuiltInComponents.LightVolume;
  [BuiltInComponents.SCREEN_PANEL_ID]: BuiltInComponents.ScreenPanel;
}

/** Native authoring shapes. Pass a registered instance to setComponent. */
export interface ComponentSetRegistry {
  [BuiltInComponents.TRANSFORM_ID]: {
    position: [number, number, number];
    rotation: [number, number, number, number];
    scale: [number, number, number];
  };
  [BuiltInComponents.SPRITE_RENDERER_ID]: BuiltInComponents.ViewOptions & {
    texture?: string;
    shader: string;
  };
  [BuiltInComponents.TEXT_RENDERER_ID]: {
    text: string;
    font: string;
    shader: string;
    fontSize?: number;
    color?: [number, number, number, number];
  };
  [BuiltInComponents.CAMERA_ID]: BuiltInComponents.CameraOptions;
  [BuiltInComponents.MESH_RENDERER_ID]: BuiltInComponents.ViewOptions & {
    mesh?: string;
    geometry?: BuiltInComponents.MeshGeometry;
    instanceData?: [number, number, number, number];
    bakeOccluder?: boolean;
    castShadows?: boolean;
    shader: string;
    scene?: string | null;
    texture?: string | null;
  };
  [BuiltInComponents.AMBIENT_LIGHT_ID]: { color?: [number, number, number]; intensity?: number };
  [BuiltInComponents.DIRECTIONAL_LIGHT_ID]: {
    direction?: [number, number, number];
    color?: [number, number, number];
    intensity?: number;
  };
  [BuiltInComponents.POINT_LIGHT_ID]: BuiltInComponents.LightOptions;
  [BuiltInComponents.SPOT_LIGHT_ID]: BuiltInComponents.SpotLightOptions;
  [BuiltInComponents.LIGHT_VOLUME_ID]: BuiltInComponents.LightVolumeOptions;
  [BuiltInComponents.SCREEN_PANEL_ID]: BuiltInComponents.ScreenPanelOptions;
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
  "core:spot_light": (data) => new BuiltInComponents.SpotLight(data),
  "core:light_volume": (data) => new BuiltInComponents.LightVolume(data),
  "core:screen_panel": (data) => new BuiltInComponents.ScreenPanel(data),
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
type NativeClass = new (...args: any[]) => NativeComponent;
type Selector = keyof ComponentRegistry | NativeClass | ComponentClass;
type Selected<S> = S extends keyof ComponentRegistry
  ? ComponentRegistry[S]
  : S extends new (
        ...args: any[]
      ) => infer T
    ? T
    : never;
type Draft<S> = S extends ComponentClass ? ComponentData<InstanceType<S>> : Selected<S>;
type EditResult<R> = R extends PromiseLike<unknown> ? never : R;
type SelectorId<S> = S extends string
  ? S
  : S extends NativeClass
    ? InstanceType<S>["id"]
    : S extends { readonly type: infer K extends string }
      ? K
      : string;
type RowFields<S extends readonly Selector[]> = {
  readonly [K in S[number] as SelectorId<K>]: Selected<K>;
};
function normalize(s: Selector): string | ComponentClass {
  return typeof s === "string" ? s : (nativeClasses.get(s) ?? (s as ComponentClass));
}
function selectorId(s: Selector): string {
  const kind = normalize(s);
  return typeof kind === "string" ? kind : _componentId(kind);
}
const nativeClasses = new Map<Function, string>([
  [BuiltInComponents.Transform, "core:transform"],
  [BuiltInComponents.SpriteRenderer, "core:sprite_renderer"],
  [BuiltInComponents.MeshRenderer, "core:mesh_renderer"],
  [BuiltInComponents.Camera, "core:camera"],
  [BuiltInComponents.TextRenderer, "core:text_renderer"],
  [BuiltInComponents.AmbientLight, "core:ambient_light"],
  [BuiltInComponents.DirectionalLight, "core:directional_light"],
  [BuiltInComponents.SpotLight, "core:spot_light"],
  [BuiltInComponents.LightVolume, "core:light_volume"],
  [BuiltInComponents.ScreenPanel, "core:screen_panel"],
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
  _send({
    type: "ComponentSet",
    entity_id,
    component_type,
    data: hostComponent(component_type, data),
  });
}

export interface CloneOptions {
  enabled?: boolean;
  recursive?: boolean;
}

function snapshotComponent<K extends keyof ComponentRegistry>(
  id: string,
  kind: K,
): ComponentRegistry[K] | null;
function snapshotComponent<T extends Component>(id: string, kind: ComponentClass<T>): T | null;
function snapshotComponent(id: string, kind: any): any {
  return readComponent(id, kind);
}
const liveComponents = new Map<string, any>();
let componentTurn = -1;
const transforms = new Map<string, any>();
const references = new WeakMap<object, Component>();
function readComponent(id: string, selector: string | ComponentClass): any {
  if (componentTurn !== _turn()) {
    componentTurn = _turn();
    liveComponents.clear();
  }
  const kind = typeof selector === "string" ? selector : _componentId(selector);
  if (typeof selector !== "string") {
    return _hydrateComponent(id, kind);
  }
  if (kind === "core:entity") {
    const metadata = readMetadata(id);
    return metadata ? { id: kind, enabled: metadata.enabled, active: metadata.active } : null;
  }
  if (kind === "core:world_transform") {
    const data = worldTransform(id);
    return data ? immutable(data) : null;
  }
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
    _native("component_patch", { id, kind, data: hostComponent(kind, { [field]: value }) });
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
    return this._entityId;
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
  get name(): string | null {
    return readMetadata(this._entityId)?.name ?? null;
  }
  hasComponent(selector: Selector): boolean {
    const kind = selectorId(selector);
    if (kind === "core:entity" || kind === "core:world_transform") return this.exists;
    // A mesh may contain thousands of inline vertices. Checking for a
    // renderer in a frame loop must not marshal the full component.
    if (kind === "core:mesh_renderer")
      return _native("component_row", { id: this.id, kind, presenceOnly: true }) !== null;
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
  clone(options: CloneOptions = {}): Entity {
    const response = _requestNow({
      type: "EntityClone",
      request_id: nextReqId(),
      entity_id: this.id,
      enabled: options.enabled,
      recursive: options.recursive,
    });
    return new Entity(response.entity_id);
  }
  /** Use false to present the latest local transform alongside per-tick graphics buffers. */
  setInterpolation(enabled: boolean): this {
    _send({ type: "EntitySetInterpolation", entity_id: this._entityId, enabled });
    return this;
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
  /** Destroy this entity and all its components. */
  destroy(): void {
    _send({ type: "EntityDestroy", entity_id: this._entityId });
  }

  /** Attach or replace a registered component instance. */
  setComponent(component: NativeComponent | Component): this {
    _setComponentImpl(this._entityId, component);
    return this;
  }

  /** Replace an existing client mesh renderer's inline geometry in one binary upload.
   * Supply position XYZ, UV and normal XYZ per vertex, followed by triangle indices. */
  setMeshGeometry(vertices: Float32Array, indices: Uint32Array, doubleSided = false): this {
    _setMeshGeometry(this._entityId, vertices, indices, doubleSided);
    return this;
  }

  /** Replace the live shape on a standalone physics collider using a packed XYZ triangle mesh. */
  setColliderGeometry(vertices: Float32Array, indices: Uint32Array, flags = 0): this {
    _setColliderGeometry(this._entityId, vertices, indices, flags);
    return this;
  }

  /** Remove a component from this entity. */
  removeComponent(selector: Selector): this {
    const component_type = selectorId(selector);
    _send({ type: "ComponentRemove", entity_id: this._entityId, component_type });
    return this;
  }

  /** Read a live component handle; edits commit synchronously. */
  getComponent<S extends Selector>(kind: S): Selected<S> | null {
    return readComponent(this._entityId, normalize(kind));
  }
  /** Copy fields now. Linked entities and component references still point to live objects. */
  copyComponent<S extends Selector>(selector: S): Draft<S> | null {
    const kind = normalize(selector);
    if (kind === "core:entity" || kind === "core:world_transform") {
      const value = readComponent(this.id, kind);
      return value === null ? null : JSON.parse(JSON.stringify(value));
    }
    const id = selectorId(selector);
    const row = _readComponentRow(this.id, id);
    if (!row) return null;
    const data = JSON.parse(JSON.stringify(row.data));
    if (typeof kind !== "string") return _componentFields(kind, data) as Draft<S>;
    const hydrated = hydrateReferences(data);
    return _componentHydrators[id]?.(hydrated) ?? hydrated;
  }
  /** Edit a detached draft; only changed fields are sent to the engine. The callback must be synchronous. */
  editComponent<
    S extends (keyof ComponentSetRegistry & keyof ComponentRegistry) | NativeClass | ComponentClass,
    R,
  >(selector: S, edit: (draft: Draft<S>) => R & EditResult<R>): this;
  editComponent(selector: Selector, edit: (draft: any) => unknown): this {
    const kind = normalize(selector);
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
    const draft = _componentHydrators[id]?.(hydrateReferences(JSON.parse(JSON.stringify(raw))));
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
      _send({
        type: "ComponentPatch",
        entity_id: this._entityId,
        component_type: id,
        data: hostComponent(id, data),
      });
    return this;
  }
  /** Replace just the rotation, preserving position and scale from other commands. */
  setEulerDegrees(x: number, y: number, z: number): this {
    return this.setRotation(new BuiltInComponents.Transform().setEulerDegrees(x, y, z).rotation);
  }
  /** Write a local XYZW quaternion without fetching the current transform. */
  setRotation(rotation: [number, number, number, number]): this {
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
   * parent.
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

/** Ordered position updates for a fixed set of entity handles. */
export class PositionBatch {
  readonly #bytes: Uint8Array;
  readonly #values: Float32Array;
  #initialized = false;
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
    if (!this.#initialized) {
      for (let i = 0; i < this.length; i++)
        if (!Number.isFinite(this.#values[i * 5 + 2]))
          throw new RangeError("Missing or non-finite position at row " + i);
      this.#initialized = true;
    }
    if (this.length) _submitPositions(this.#bytes);
  }
}

/** Entity and component management. */
export class LoadedScene {
  readonly path: string;
  readonly loadTime: number;
  readonly entityCount: number;
  private readonly byName: Map<string, Entity>;
  protected readonly all: Entity[];
  constructor(data: LoadedSceneData) {
    this.path = data.path ?? "";
    this.loadTime = data.loadTime;
    this.all = data.entityIds.map((id) => new Entity(id));
    this.entityCount = this.all.length;
    this.byName = new Map(
      Object.entries(data.scriptIds).map(([name, id]) => [name, new Entity(id)]),
    );
  }
  /** Optional lookup for a scene-local script ID. */
  find(scriptId: string): Entity | null {
    return this.byName.get(scriptId) ?? null;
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
    return this.all[0]!;
  }
}

export const Prefab = {
  /** Spawn an authored prefab immediately. No prefab code runs during discovery. */
  spawn(path: string): PrefabInstance {
    const response = _requestNow({ type: "PrefabSpawn", request_id: nextReqId(), path });
    return new PrefabInstance(scriptFields(response.scene) as LoadedSceneData);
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

/** Snapshot membership with live component values. Use named selectors for inferred aliases. */
function query<const S extends readonly Selector[]>(
  selectors: S,
): readonly Readonly<QueryResult<Entity, RowFields<S>>>[];
function query<const S extends Record<string, Selector>>(
  selectors: S & { entity?: never },
): readonly ({ readonly entity: Entity } & { readonly [K in keyof S]: Selected<S[K]> })[];
function query(input: readonly Selector[] | Record<string, Selector>): readonly unknown[] {
  const named = !Array.isArray(input);
  const names = named ? Object.keys(input) : undefined;
  if (names?.includes("entity")) throw new Error("The query alias 'entity' is reserved");
  const selectors: (string | ComponentClass)[] = Object.values(input).map(normalize);
  const kinds = selectors.map((s) => (typeof s === "string" ? s : _componentId(s)));
  const make = (id: string) => {
    const entity = new Entity(id);
    const fields = Object.fromEntries(
      selectors.map((s, i) => [names?.[i] ?? kinds[i], readComponent(id, s)]),
    );
    return names
      ? Object.freeze({ entity, ...fields })
      : Object.freeze({ entity, components: Object.freeze(fields) });
  };
  if (kinds.length && selectors.every((s) => typeof s !== "string" || s === "core:transform"))
    return liveQuery(kinds, make, names);
  return Object.freeze(queryEntityIds(kinds).map(make));
}

/** Detached data in the selected scene's model space. Node transforms are already applied. */
export interface MeshInfo {
  min: [number, number, number];
  max: [number, number, number];
  vertexCount: number;
  triangleCount: number;
  materialCount: number;
  /** Present for bounded, usable triangle sets when collision was requested. */
  geometry?: {
    vertices: [number, number, number][];
    indices: [number, number, number][];
  };
  /** Optional non-coplanar convex support points for moving bodies. */
  hull?: [number, number, number][];
}

export const Scene = {
  /** Recursively list model candidates in the calling mod's VFS folder. */
  listMeshes(prefix: string): string[] {
    return _native("mesh_list", { prefix });
  },
  /** Import CPU mesh data once at setup. Cache the result for repeat spawns. */
  inspectMesh(path: string, options: { scene?: string; collision?: boolean } = {}): MeshInfo {
    return _native("mesh_info", { path, scene: options.scene, collision: options.collision });
  },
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
  find(target: string | EntityReference): Entity | null {
    const id = typeof target === "string" ? target : target.id;
    return entityAlive(id) ? new Entity(id) : null;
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
    return new LoadedScene(scriptFields(response.scene) as LoadedSceneData);
  },
  /** Embed an entity or opaque entity ID in any component field. */
  ref(target: EntityReference | string): EntityRef {
    return new EntityRef(target);
  },
  /** Create a new entity and return it. */
  createEntity(): Entity {
    return new Entity(_requestNow({ type: "EntityCreate", request_id: nextReqId() }).entity_id);
  },

  /** @deprecated Use entity.destroy(). */
  destroyEntity(entityId: string): void {
    _send({ type: "EntityDestroy", entity_id: entityId });
  },

  /** Return all living entities. */
  listEntities(): readonly Entity[] {
    return Object.freeze(listEntityIds().map((id) => new Entity(id)));
  },

  /** @deprecated Use entity.removeComponent(). */
  removeComponent(entityId: string, selector: Selector): void {
    const component_type = selectorId(selector);
    _send({ type: "ComponentRemove", entity_id: entityId, component_type });
  },

  /** @deprecated Use entity.getComponent(). */
  getComponent: snapshotComponent,
  query,

  /**
   * Convenience: create an entity and attach `core:transform` + `core:sprite_renderer`.
   * The sprite becomes visible as soon as both components are set.
   */
  spawnSprite(
    texture: string,
    shader: string,
    position: [number, number, number],
    scale: [number, number, number] = [1, 1, 1],
    options: BuiltInComponents.ViewOptions = {},
  ): Entity {
    return Scene.createEntity()
      .setComponent(new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale }))
      .setComponent(new BuiltInComponents.SpriteRenderer({ ...options, texture, shader }));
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
      fontSize?: number;
      color?: [number, number, number, number];
    },
  ): Entity {
    return Scene.createEntity()
      .setComponent(
        new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale: [1, 1, 1] }),
      )
      .setComponent(
        new BuiltInComponents.TextRenderer({
          text,
          shader: options.shader,
          font: options.font,
          fontSize: options.fontSize ?? 24,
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
    options: BuiltInComponents.ViewOptions & {
      bakeOccluder?: boolean;
      castShadows?: boolean;
      instanceData?: [number, number, number, number];
      texture?: string | null;
      scene?: string | null;
      scale?: [number, number, number];
    } = {},
  ): Entity {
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
          bakeOccluder: options.bakeOccluder,
          instanceData: options.instanceData,
          castShadows: options.castShadows,
          cameraFeed: options.cameraFeed,
          visibility: options.visibility,
          texture: options.texture ?? null,
          scene: options.scene ?? null,
        }),
      );
  },

  /** @deprecated Use entity.move(). */
  moveEntity(entityId: string, position: [number, number, number]): void {
    if (!_pose(entityId, 0, position)) _send({ type: "EntityMove", entity_id: entityId, position });
  },

  /** @deprecated Use entity.setParent(). */
  setParent(entityId: string, parentId: string | null): void {
    _send({ type: "EntitySetParent", entity_id: entityId, parent_id: parentId });
  },

  /** @deprecated Use entity.getParent(). */
  getParent(entityId: string): string | null {
    return readMetadata(entityId)?.parent ?? null;
  },

  /** @deprecated Use entity.getChildren(). */
  getChildren(entityId: string): readonly string[] {
    return [...(readMetadata(entityId)?.children ?? [])];
  },

  /**
   * Convenience: create an entity and attach `core:ambient_light`.
   * Multiple ambient lights are additive.
   */
  addAmbientLight(color: [number, number, number] = [1, 1, 1], intensity: number = 0.1): Entity {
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
  ): Entity {
    const entity = Scene.createEntity();
    entity.setComponent(new BuiltInComponents.DirectionalLight({ direction, color, intensity }));
    return entity;
  },

  /** Add a mod-owned screen panel without a world-space transform. */
  addScreenPanel(options: BuiltInComponents.ScreenPanelOptions = {}): Entity {
    return Scene.createEntity().setComponent(new BuiltInComponents.ScreenPanel(options));
  },

  /** Attach a precomputed light field or define a volume for authoring. */
  addLightVolume(
    position: [number, number, number],
    options: BuiltInComponents.LightVolumeOptions = {},
  ): Entity {
    return Scene.createEntity()
      .setComponent(
        new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale: [1, 1, 1] }),
      )
      .setComponent(new BuiltInComponents.LightVolume(options));
  },

  /** Create a spotlight. Rotate its transform or parent to aim the beam. */
  addSpotLight(
    position: [number, number, number],
    options: BuiltInComponents.SpotLightOptions = {},
  ): Entity {
    return Scene.createEntity()
      .setComponent(
        new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale: [1, 1, 1] }),
      )
      .setComponent(new BuiltInComponents.SpotLight(options));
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
  ): Entity {
    const entity = Scene.createEntity();
    entity.setComponent(
      new BuiltInComponents.Transform({ position, rotation: [0, 0, 0, 1], scale: [1, 1, 1] }),
    );
    entity.setComponent(new BuiltInComponents.PointLight({ color, intensity, range }));
    return entity;
  },
};
