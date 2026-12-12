import { scriptFields } from "../host-fields.ts";
import type { JsonValue, ModManifest, EventPayloads } from "../types.ts";
import { _msgCallbacks, _send, nextReqId } from "../shared.ts";
import { _requestNow } from "../transport.ts";
import { Engine } from "./engine.ts";
/** Query information about loaded mods. */
export const Mods = {
  /** Read the loaded registry in dependency order. */
  all(): ModManifest[] {
    return _requestNow({ type: "ModListRequest", request_id: nextReqId() }).mods.map(scriptFields);
  },
  /** Read an optional mod's manifest without throwing for a missing ID. */
  find(id: string): ModManifest | null {
    return Mods.all().find((m) => m.id === id) ?? null;
  },
  /** @deprecated Use Mods.all(). */
  async list(): Promise<ModManifest[]> {
    return Mods.all();
  },
  /** @deprecated Use Mods.find(id) and handle null for an absent mod. */
  async get(id: string): Promise<ModManifest> {
    return scriptFields(
      _requestNow({ type: "ModGetRequest", mod_id: id, request_id: nextReqId() }).manifest,
    ) as ModManifest;
  },
};

type Incoming = EventPayloads["modMessage"];
type ResponseValue = JsonValue | undefined;
function notify<T extends JsonValue>(id: string, message: T): void {
  _send({ type: "ModMessageSend", target_mod_id: id, request_id: null, payload: message });
}
function sendRaw(id: string, message: JsonValue, timeoutMs: number): Promise<JsonValue> {
  return new Promise((resolve, reject) => {
    if (!Number.isFinite(timeoutMs) || timeoutMs < 0)
      throw new RangeError("Invalid message timeout in milliseconds");
    const request_id = nextReqId();
    const timer = setTimeout(() => {
      if (!_msgCallbacks.delete(request_id)) return;
      reject(new Error("Message to '" + id + "' timed out after " + timeoutMs + "ms"));
      _send({ type: "ModMessageCancel", request_id });
    }, timeoutMs);
    _msgCallbacks.set(request_id, {
      resolve(value) {
        clearTimeout(timer);
        resolve(value);
      },
      reject(error) {
        clearTimeout(timer);
        reject(error);
      },
    });
    try {
      _send({ type: "ModMessageSend", target_mod_id: id, request_id, payload: message });
    } catch (error) {
      clearTimeout(timer);
      _msgCallbacks.delete(request_id);
      reject(error);
    }
  });
}
function request<T>(
  id: string,
  message: JsonValue,
  options: { timeoutMs?: number; parse: (reply: JsonValue) => T },
): Promise<T>;
function request(
  id: string,
  message: JsonValue,
  options?: { timeoutMs?: number },
): Promise<JsonValue>;
async function request(
  id: string,
  message: JsonValue,
  options?: { timeoutMs?: number; parse?: (reply: JsonValue) => unknown },
): Promise<unknown> {
  const result = await sendRaw(id, message, options?.timeoutMs ?? 5000);
  return options?.parse ? options.parse(result) : result;
}
function reply(request_id: string, payload: JsonValue) {
  _send({ type: "ModMessageReply", request_id, payload });
}
/** Send JSON to another loaded mod. Timeouts use simulation milliseconds. */
export const Message = {
  notify,
  request,
  onNotification(handler: (payload: Incoming) => void | Promise<void>): () => void {
    return Engine.on("modMessage", (p) => {
      if (p.requestId === undefined) return handler(p);
    });
  },
  /** Return undefined to ignore a request. Null is a valid reply. */
  onRequest(handler: (payload: Incoming) => ResponseValue | Promise<ResponseValue>): () => void {
    return Engine.on("modMessage", async (p) => {
      if (p.requestId === undefined) return;
      const result = await handler(p);
      if (result !== undefined) reply(p.requestId, result);
    });
  },
  /** @deprecated Use Message.notify. */
  sendAndForget: notify,
  /** @deprecated Use Message.request with a reply parser. */
  send<T extends JsonValue, U extends JsonValue>(
    id: string,
    message: T,
    timeout: number,
  ): Promise<U> {
    return sendRaw(id, message, timeout) as Promise<U>;
  },
  /** @deprecated Use onRequest or onNotification. This legacy handler ignores null. */
  registerMessageHandler(handler: (payload: Incoming) => JsonValue | null): () => void {
    return Engine.on("modMessage", (p) => {
      const result = handler(p);
      if (p.requestId !== undefined && result !== null) reply(p.requestId, result);
    });
  },
};
