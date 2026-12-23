import { scriptComponent } from "./host-fields.ts";
/** Private synchronous Wasm boundary for engine capabilities. */
import { readPose, writePose, moveMany, graphicsWrite } from "./typed.ts";
type Native = (payload: string) => string;
const native = (globalThis as unknown as { __engineCall?: Native }).__engineCall;
let deliver: (message: any) => void = () => {};
type RemovalObserver = (removed?: string[], kind?: string) => void;
let afterRemoval: RemovalObserver = () => {};
export function _installRemovalObserver(callback: RemovalObserver): void {
  afterRemoval = callback;
}
// During a delivery, the world changes only through synchronous host calls.
const metadata = new Map<string, any>();
const reads = new Map<string, any>();
export type ComponentRow = { data: any; instance_id: string | null; ancestors?: string[] };
// Immutable page indexes can be reinstalled in O(1). Same-turn edits shadow
// them in componentRows until the next authoritative sync.
type RowIndex = ReadonlyMap<string, ComponentRow>;
let scripted: ReadonlyMap<string, RowIndex> | undefined;
let poses: RowIndex | undefined;
export let customEpoch = 0;
export let poseEpoch = 0;
export function _installScriptRows(rows: ReadonlyMap<string, RowIndex>): void {
  scripted = rows;
  customEpoch++;
}
export function _installPoseRows(rows: RowIndex): void {
  poses = rows;
}
export function _invalidateColumns(): void {
  reads.clear();
  scripted = undefined;
  poses = undefined;
  customEpoch++;
  poseEpoch++;
  componentRows.clear();
  poseReaders.clear();
  aliasedKinds.clear();
}
const componentRows = new Map<string, Map<string, ComponentRow | null>>();
// Reverse dependencies only for poses actually read within this delivery.
const poseReaders = new Map<string, Set<string>>();
const nativeHandle = /^(0|[1-9]\d*):(0|[1-9]\d*)$/;
const aliasedKinds = new Set<string>();
const liveEntities = new Map<string, boolean>();
export function _entityAlive(id: string): boolean {
  const cached = liveEntities.get(id);
  if (cached !== undefined) return cached;
  if (poses?.has(id)) return true;
  const alive = _native("entity_alive", { id }) as boolean;
  liveEntities.set(id, alive);
  return alive;
}
let turn = 0;
export const _turn = (): number => turn;
const readOperations = new Set([
  "entity_record",
  "entity_list",
  "query_entities",
  "query_tags",
  "scene_info",
  "mesh_list",
  "mesh_info",
]);
export function _beginTurn(): void {
  turn++;
  _invalidateColumns();
  metadata.clear();
  liveEntities.clear();
}
function rowsFor(kind: string): Map<string, ComponentRow | null> {
  let rows = componentRows.get(kind);
  if (!rows) {
    rows = new Map();
    componentRows.set(kind, rows);
  }
  return rows;
}
export function _rememberComponentRow(id: string, kind: string, row: ComponentRow): void {
  liveEntities.set(id, true);
  rowsFor(kind).set(id, row);
}
export function _readComponentRow(id: string, kind: string): ComponentRow | null {
  const rows = rowsFor(kind);
  const cached = rows.get(id);
  if (cached !== undefined) return cached;
  const seeded = kind === "core:transform" ? poses?.get(id) : scripted?.get(kind)?.get(id);
  if (seeded) return seeded;
  const row =
    (kind === "core:transform" || kind === "core:world_transform") && nativeHandle.test(id)
      ? (readPose(id, kind === "core:world_transform") ?? null)
      : (_native("component_row", { id, kind }) as ComponentRow | null);
  if (!nativeHandle.test(id)) aliasedKinds.add(kind);
  if (row) row.data = scriptComponent(kind, row.data);
  if (row?.ancestors) {
    for (const ancestor of row.ancestors) {
      let readers = poseReaders.get(ancestor);
      if (!readers) poseReaders.set(ancestor, (readers = new Set()));
      readers.add(id);
    }
  }
  if (row !== null) liveEntities.set(id, true);
  rows.set(id, row);
  return row;
}
export function _commitScalarRow(id: string, kind: string, row: ComponentRow): void {
  customEpoch++;
  // Scene.snapshot reads entity_record through the generic cache.
  reads.clear();
  if (aliasedKinds.has(kind)) componentRows.delete(kind);
  _rememberComponentRow(id, kind, row);
}
export function _setColliderGeometry(
  id: string,
  vertices: Float32Array,
  indices: Uint32Array,
  flags: number,
): void {
  if (
    !(vertices instanceof Float32Array) ||
    vertices.length < 9 ||
    vertices.length % 3 ||
    vertices.length > 65536 * 3 ||
    !(indices instanceof Uint32Array) ||
    !indices.length ||
    indices.length % 3 ||
    indices.length > 393216
  )
    throw Error("Invalid indexed collider geometry");
  uploadIndexedGeometry(
    { action: "setColliderGeometry", entity: id, vertices: vertices.length / 3, flags },
    vertices,
    indices,
  );
  invalidateWrite("component_patch", { id, kind: "core:collider" }, "");
}
export function _setMeshGeometry(
  id: string,
  vertices: Float32Array,
  indices: Uint32Array,
  doubleSided: boolean,
): void {
  if (
    !(vertices instanceof Float32Array) ||
    vertices.length < 24 ||
    vertices.length % 8 ||
    vertices.length > 65536 * 8 ||
    !(indices instanceof Uint32Array) ||
    indices.length < 3 ||
    indices.length % 3 ||
    indices.length > 393216
  )
    throw Error("Invalid indexed mesh geometry");
  uploadIndexedGeometry(
    { action: "setMeshGeometry", entity: id, vertices: vertices.length / 8, doubleSided },
    vertices,
    indices,
  );
  invalidateWrite("component_patch", { id, kind: "core:mesh_renderer" }, "");
}
function uploadIndexedGeometry(
  metadata: object,
  vertices: Float32Array,
  indices: Uint32Array,
): void {
  const bytes = new Uint8Array(vertices.byteLength + indices.byteLength);
  bytes.set(new Uint8Array(vertices.buffer, vertices.byteOffset, vertices.byteLength));
  bytes.set(
    new Uint8Array(indices.buffer, indices.byteOffset, indices.byteLength),
    vertices.byteLength,
  );
  graphicsWrite(JSON.stringify(metadata), bytes);
}
function invalidateWrite(op: string, args: object, payload: string): void {
  reads.clear();
  metadata.clear();
  poseEpoch++;
  poses = undefined;
  const call = args as {
    id?: string;
    kind?: string;
    message?: {
      type: string;
      entity_id?: string;
      component_type?: string;
      request?: { action?: string };
    };
  };
  if (call.message?.type === "PhysicsRequest" && !payload.includes('"default:physics_world"')) {
    // Synchronizing Rapier may create a missing transform, refresh status/state or
    // write poses on teleport. Authored script components are not touched.
    for (const kind of ["core:transform", "core:rigid_body_state", "core:physics_status"])
      componentRows.delete(kind);
    if (call.message.request?.action === "teleport") {
      componentRows.delete("core:world_transform");
      poseReaders.clear();
    }
    return;
  }
  const kind =
    op === "component_patch"
      ? call.kind
      : call.message?.type === "ComponentPatch" || call.message?.type === "ComponentSet"
        ? call.message.component_type
        : undefined;
  // Physics normalization can create a default world. Structural commands
  // and other effects fall back to clearing all component reads.
  const id = call.id ?? call.message?.entity_id;
  if (
    !kind ||
    !id ||
    id === "default:physics_world" ||
    kind === "core:entity" ||
    kind === "core:rigid_body" ||
    kind === "core:collider" ||
    payload.includes('"default:physics_world"')
  ) {
    _invalidateColumns();
    liveEntities.clear();
    return;
  }
  if (scripted?.has(kind)) scripted = undefined;
  customEpoch++;
  if (nativeHandle.test(id) && !aliasedKinds.has(kind)) componentRows.get(kind)?.delete(id);
  else componentRows.delete(kind);
  if (kind === "core:transform") {
    if (!nativeHandle.test(id)) {
      componentRows.delete("core:world_transform");
      poseReaders.clear();
    } else {
      const poses = componentRows.get("core:world_transform");
      for (const reader of poseReaders.get(id) ?? []) poses?.delete(reader);
    }
  }
}
function drain(messages: string): void {
  if (messages) for (const message of JSON.parse(messages)) deliver(message);
}

// Field 0 is move (creates a missing transform). Fields 1-3 patch an
// existing component only, preserving edits from earlier calls.
export function _pose(id: string, field: number, v: unknown): boolean {
  if (!nativeHandle.test(id) || !Array.isArray(v) || v.length !== (field === 2 ? 4 : 3))
    return false;
  const x = v[0],
    y = v[1],
    z = v[2],
    w = field === 2 ? v[3] : 0;
  if (!Number.isFinite(x) || !Number.isFinite(y) || !Number.isFinite(z) || !Number.isFinite(w))
    throw new Error("Non-finite transform");
  reads.clear();
  poseEpoch++;
  poses = undefined;
  if (aliasedKinds.has("core:transform")) componentRows.delete("core:transform");
  else componentRows.get("core:transform")?.delete(id);
  const dependent = poseReaders.get(id);
  if (dependent) {
    const poses = componentRows.get("core:world_transform");
    for (const reader of dependent) poses?.delete(reader);
  }
  drain(writePose(id, field, x, y, z, w));
  return true;
}
export function _submitPositions(bytes: Uint8Array): void {
  poseEpoch++;
  poses = undefined;
  reads.clear();
  metadata.clear();
  componentRows.delete("core:transform");
  componentRows.delete("core:world_transform");
  poseReaders.clear();
  drain(moveMany(bytes));
}
export function _installDispatcher(callback: (message: any) => void): void {
  deliver = callback;
}
export function _native(op: string, args: object = {}): any {
  if (!native) throw new Error("The API requires the embedded Whatever runtime");
  const metaId = op === "entity_metadata" ? (args as { id: string }).id : undefined;
  if (metaId !== undefined && metadata.has(metaId)) return metadata.get(metaId);
  const payload = JSON.stringify({ op, ...args });
  const cacheable = readOperations.has(op);
  if (cacheable && reads.has(payload)) return reads.get(payload);
  if (op === "command" || op === "component_patch") invalidateWrite(op, args, payload);
  const result = JSON.parse(native(payload));
  if (result.error) throw new Error(result.error);
  if (metaId !== undefined) metadata.set(metaId, result.value);
  else if (cacheable) reads.set(payload, result.value);
  return result.value;
}
export function _command(message: any): void {
  const track = message.type === "EntityDestroy" || message.type === "ComponentRemove";
  const result = _native("command", track ? { message, track_removal: true } : { message }) ?? [];
  if (track) afterRemoval(result.removed, message.component_type);
  const messages = result.messages ?? result;
  for (const message of messages) deliver(message);
}
export function _requestNow(message: any): any {
  const messages = _native("command", { message }) ?? [];
  const response = messages.find((candidate: any) => candidate.request_id === message.request_id);
  for (const candidate of messages) if (candidate !== response) deliver(candidate);
  if (!response) throw new Error("Engine operation did not return synchronously");
  if (response.error) throw new Error(response.error);
  return response;
}
export const _now = (): number => _native("clock");
export const _memory = (): Omit<import("./profiler.ts").MemoryUsage, "heapUsed"> & {
  heap_used: number;
} => _native("memory");
