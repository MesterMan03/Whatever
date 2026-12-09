/** Private synchronous Wasm boundary for engine capabilities. */
type Native = (payload: string) => string;
const native = (globalThis as unknown as { __engineCall?: Native }).__engineCall;
let deliver: (message: any) => void = () => {};
let afterRemoval: () => void = () => {};
export function _installRemovalObserver(callback: () => void): void {
  afterRemoval = callback;
}
// During a delivery, the world changes only through synchronous host calls.
const reads = new Map<string, any>();
export type ComponentRow = { data: any; instance_id: string | null; ancestors?: string[] };
const componentRows = new Map<string, Map<string, ComponentRow | null>>();
// Reverse dependencies only for poses actually read within this delivery.
const poseReaders = new Map<string, Set<string>>();
const nativeHandle = /^(0|[1-9]\d*):(0|[1-9]\d*)$/;
const aliasedKinds = new Set<string>();
const liveEntities = new Map<string, boolean>();
export function _entityAlive(id: string): boolean {
  const cached = liveEntities.get(id);
  if (cached !== undefined) return cached;
  const alive = _native("entity_alive", { id }) as boolean;
  liveEntities.set(id, alive);
  return alive;
}
let turn = 0;
export const _turn = (): number => turn;
const readOperations = new Set([
  "entity_metadata",
  "entity_record",
  "entity_list",
  "query_entities",
  "query_tags",
  "scene_info",
]);
export function _beginTurn(): void {
  turn++;
  reads.clear();
  componentRows.clear();
  poseReaders.clear();
  aliasedKinds.clear();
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
  const row = _native("component_row", { id, kind }) as ComponentRow | null;
  if (!nativeHandle.test(id)) aliasedKinds.add(kind);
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
function invalidateWrite(op: string, args: object, payload: string): void {
  reads.clear();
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
    id.startsWith("pending:") ||
    id === "default:physics_world" ||
    kind === "core:entity" ||
    kind === "core:rigid_body" ||
    kind === "core:collider" ||
    payload.includes('"default:physics_world"')
  ) {
    componentRows.clear();
    poseReaders.clear();
    aliasedKinds.clear();
    liveEntities.clear();
    return;
  }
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
export function _installDispatcher(callback: (message: any) => void): void {
  deliver = callback;
}
export function _native(op: string, args: object = {}): any {
  if (!native) throw new Error("The API requires the embedded Whatever runtime");
  const payload = JSON.stringify({ op, ...args });
  const cacheable = readOperations.has(op);
  if (cacheable && reads.has(payload)) return reads.get(payload);
  if (op === "command" || op === "component_patch") invalidateWrite(op, args, payload);
  const result = JSON.parse(native(payload));
  if (result.error) throw new Error(result.error);
  if (cacheable) reads.set(payload, result.value);
  return result.value;
}
export function _command(message: any): void {
  const messages = _native("command", { message }) ?? [];
  if (message.type === "EntityDestroy" || message.type === "ComponentRemove") afterRemoval();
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
export const _memory = (): { heap_used: number; rss: number } => _native("memory");
export function _exit(_code: number): never {
  throw new Error("Mod execution stopped");
}
