import { scriptFields, hostOptions } from "../host-fields.ts";
import { _send, nextReqId } from "../shared.ts";
import { _getMode } from "../environment.ts";
import {
  SpecificationDefinition,
  StructDefinition,
  packetSchema,
  toWire,
  fromWire,
  type SchemaValue,
  type States,
  type Fields,
  type Direction,
  type PacketPath,
  type PacketData,
  type DecodedPacket,
} from "./schema.ts";
import { dataProxy } from "./data.ts";

export type ClientTrustPolicy = "strict" | "tofu";
export type DeliveryKind = "stream" | "datagram";
export interface ClientConnectOptions {
  address: string;
  /** Default: strict. TOFU first tries certificate validation, then remembers an untrusted server's key. */
  trust?: ClientTrustPolicy;
}
export interface ServerListenOptions {
  address: string;
  /** Concurrent connections, including pending handshakes. Default: 128. */
  maxClients?: number;
}
export interface SteamNetworkStatus {
  readonly available: boolean;
  readonly online: boolean;
  readonly overlay: boolean;
  /** A join request is never followed automatically. Keep 64-bit IDs as strings. */
  readonly invitation: { readonly lobbyId: string; readonly accepted: boolean } | null;
}
export interface SteamHostOptions {
  /** Invite-only by default. Friends-only also permits friends to join by ID. */
  visibility?: "private" | "friends";
  /** Guest slots, excluding the host. Range 1 to 249. */
  maxClients?: number;
  /** Steam P2P virtual port, from 0 to 999. Published with the lobby. */
  virtualPort?: number;
}
export interface SteamHostInfo {
  readonly address: string;
  readonly transport: "steam";
  readonly lobbyId: string;
  readonly visibility: "private" | "friends";
}
export interface SteamJoinOptions {
  lobbyId: string;
}
export interface PeerConnectionInfo {
  readonly transport?: "steam" | "quic";
  readonly steamId?: string;
  readonly lobbyId?: string;
  readonly address: string;
  readonly maxDatagramSize: number | null;
}
export interface ServerListenerInfo {
  readonly address: string;
  readonly transport?: "steam" | "quic";
  readonly lobbyId?: string;
  readonly visibility?: "private" | "friends";
}
export interface PacketSendOptions {
  /** Default: stream. Datagrams are unordered, may be lost, and must fit maxDatagramSize. */ transport?: DeliveryKind;
}
export interface PacketReceiveContext {
  readonly transport: DeliveryKind;
}
export interface RegisteredPacketInfo {
  readonly id: number;
  readonly packet: string;
  readonly state: string;
  readonly direction: Direction;
}
export interface ClientHandle<D> {
  readonly id: string;
  readonly connected: boolean;
  readonly connection?: PeerConnectionInfo;
  readonly data: D;
  flushData(): Promise<void>;
}

type Handler = (...args: any[]) => void | Promise<void>;
type RegistrationInfo = {
  registrationId: string;
  specificationId: string;
  fingerprint: string;
  packets: RegisteredPacketInfo[];
};
const pending = new Map<string, { resolve(value: any): void; reject(error: Error): void }>();
const endpoints = new Map<string, (message: NetworkEvent) => void>();
function request(value: object): Promise<any> {
  return new Promise((resolve, reject) => {
    const request_id = nextReqId();
    pending.set(request_id, { resolve, reject });
    try {
      _send({ type: "NetworkRequest", request_id, request: value });
    } catch (error) {
      pending.delete(request_id);
      reject(error);
    }
  });
}
export async function readSteamStatus(): Promise<SteamNetworkStatus> {
  const status: SteamNetworkStatus = await request({ op: "SteamStatus" });
  if (status.invitation) Object.freeze(status.invitation);
  return Object.freeze(status);
}
export async function dismissSteamInvitation(lobbyId: string): Promise<void> {
  await request({ op: "DismissSteamInvite", lobby_id: lobbyId });
}
export function handleResponse(message: {
  request_id: string;
  result: unknown;
  error: string | null;
}): void {
  const callback = pending.get(message.request_id);
  if (!callback) return;
  pending.delete(message.request_id);
  message.error ? callback.reject(new Error(message.error)) : callback.resolve(message.result);
}
const logError = (error: unknown) =>
  _send({
    type: "Log",
    level: "error",
    message: "Network callback/data update failed: " + String(error),
  });
async function invoke(handlers: Iterable<Handler>, ...args: any[]): Promise<void> {
  for (const handler of handlers) await handler(...args);
}
function delivery(options?: PacketSendOptions): DeliveryKind {
  const value = options?.transport ?? "stream";
  if (value !== "stream" && value !== "datagram")
    throw new Error("Expected stream or datagram transport");
  return value;
}
class Peer<D> implements ClientHandle<D> {
  private connectedState = true;
  get connected(): boolean {
    return this.connectedState;
  }
  markDisconnected(): void {
    this.connectedState = false;
  }
  readonly data: D;
  private writes = new Set<Promise<unknown>>();
  private failure: unknown;
  constructor(
    readonly id: string,
    registration: string,
    data: unknown,
    schema: StructDefinition<Fields>,
    readonly connection?: PeerConnectionInfo,
  ) {
    Object.defineProperty(this, "id", { value: id, writable: false, configurable: false });
    this.data = dataProxy<D>(schema.schema, fromWire(schema.schema, data), (wire) => {
      if (!this.connected) throw new Error("Client is disconnected");
      const operation = request({
        op: "UpdateClientData",
        registration_id: registration,
        client_id: id,
        data: wire,
      });
      this.writes.add(operation);
      void operation.then(
        () => this.writes.delete(operation),
        (error) => {
          this.writes.delete(operation);
          this.failure = error;
          logError(error);
        },
      );
    });
    Object.defineProperty(this, "data", { value: this.data, writable: false, configurable: false });
  }
  async flushData(): Promise<void> {
    await Promise.all(this.writes);
    if (this.failure) throw this.failure;
  }
}
class Endpoint<S extends States> {
  readonly id: string;
  readonly specificationId: string;
  readonly fingerprint: string;
  readonly packets: readonly RegisteredPacketInfo[];
  protected active = true;
  protected handlers = new Map<string, Set<Handler>>();
  private tails = new Map<string, Promise<void>>();
  constructor(
    protected specification: SpecificationDefinition<S>,
    info: RegistrationInfo,
    protected outgoing: Direction,
  ) {
    this.id = info.registrationId;
    this.specificationId = info.specificationId;
    this.fingerprint = info.fingerprint;
    this.packets = Object.freeze(info.packets.map((packet) => Object.freeze(packet)));
    endpoints.set(this.id, (message) => this.receive(message));
  }
  protected check(): void {
    if (!this.active) throw new Error("Network registration is closed");
  }
  protected subscribe(direction: Direction, packet: string, handler: Handler): () => void {
    this.check();
    packetSchema(this.specification, direction, packet);
    const handlers = this.handlers.get(packet) ?? new Set<Handler>();
    handlers.add(handler);
    this.handlers.set(packet, handlers);
    return () => {
      handlers.delete(handler);
    };
  }
  protected payload(packet: string, data: unknown): unknown {
    this.check();
    return toWire(packetSchema(this.specification, this.outgoing, packet), data);
  }
  protected async encode(packet: string, data: unknown): Promise<Uint8Array> {
    const result = await request({
      op: "Encode",
      registration_id: this.id,
      packet,
      data: this.payload(packet, data),
    });
    return Uint8Array.from(Buffer.from(result.bytes, "base64"));
  }
  /** Offline inspection in either direction. Includes the u16 ID, without the stream length prefix. */
  async decodePacket(bytes: Uint8Array): Promise<DecodedPacket<S>> {
    this.check();
    if (!(bytes instanceof Uint8Array) || bytes.length > 1_048_576)
      throw new Error("Expected packet bytes within size limit");
    const result = await request({
      op: "Decode",
      registration_id: this.id,
      bytes: Buffer.from(bytes).toString("base64"),
    });
    return {
      ...result,
      data: fromWire(
        packetSchema(this.specification, result.direction, result.packet),
        result.data,
      ),
    };
  }
  protected enqueue(
    message: Exclude<NetworkEvent, { event: "stopped" }>,
    operation: () => Promise<void>,
    queueKey = message.clientId,
  ): void {
    const key = message.clientId;
    const task = (this.tails.get(queueKey) ?? Promise.resolve()).then(async () => {
      let failure: string | null = null;
      try {
        await operation();
      } catch (error) {
        failure = String(error);
        logError(error);
      }
      if (message.event !== "disconnected" && message.eventId) {
        try {
          await request({
            op: "EventDone",
            registration_id: this.id,
            client_id: key,
            event_id: message.eventId,
            error: failure,
          });
        } catch (error) {
          if (this.active && this.peerAlive(key)) logError(error);
        }
      }
    });
    this.tails.set(queueKey, task);
    void task.finally(() => {
      if (this.tails.get(queueKey) === task) this.tails.delete(queueKey);
    });
  }
  protected peerAlive(_id: string): boolean {
    return false;
  }
  async close(): Promise<void> {
    this.check();
    await request({ op: "Close", registration_id: this.id });
    this.active = false;
    this.handlers.clear();
    endpoints.delete(this.id);
  }
  protected receive(_message: NetworkEvent): void {}
}
export class ClientEndpoint<S extends States> extends Endpoint<S> {
  private peerId: string | undefined;
  private connecting = false;
  private connectionState: PeerConnectionInfo | undefined;
  private connects = new Set<Handler>();
  private disconnects = new Set<Handler>();
  get connected(): boolean {
    return this.peerId !== undefined;
  }
  get connection(): PeerConnectionInfo | undefined {
    return this.connectionState;
  }
  constructor(spec: SpecificationDefinition<S>, info: RegistrationInfo) {
    super(spec, info, "serverbound");
  }
  async connect(options: ClientConnectOptions): Promise<PeerConnectionInfo> {
    const trust = options.trust ?? "strict";
    if (trust !== "strict" && trust !== "tofu")
      throw new Error("Expected strict or tofu trust policy");
    return this.beginConnect({
      op: "Connect",
      registration_id: this.id,
      address: options.address,
      trust,
    });
  }
  async connectSteam(options: SteamJoinOptions): Promise<PeerConnectionInfo> {
    return this.beginConnect({
      op: "ConnectSteam",
      registration_id: this.id,
      lobby_id: options.lobbyId,
    });
  }
  private async beginConnect(operation: object): Promise<PeerConnectionInfo> {
    this.check();
    if (this.connected || this.connecting)
      throw new Error("Client is already connected or connecting");
    this.connecting = true;
    try {
      return Object.freeze(await request(operation));
    } finally {
      this.connecting = false;
    }
  }
  async disconnect(): Promise<void> {
    this.check();
    await request({ op: "Disconnect", registration_id: this.id, client_id: null, reason: null });
  }
  onConnect(handler: (connection: PeerConnectionInfo) => void | Promise<void>): () => void {
    this.check();
    this.connects.add(handler);
    return () => {
      this.connects.delete(handler);
    };
  }
  onDisconnect(handler: (reason: string) => void | Promise<void>): () => void {
    this.check();
    this.disconnects.add(handler);
    return () => {
      this.disconnects.delete(handler);
    };
  }
  encodePacket<P extends PacketPath<S, "serverbound">>(
    packet: P,
    data: NoInfer<PacketData<S, "serverbound", P>>,
  ): Promise<Uint8Array> {
    return this.encode(packet, data);
  }
  on<P extends PacketPath<S, "clientbound">>(
    packet: P,
    handler: (
      data: PacketData<S, "clientbound", P>,
      context: PacketReceiveContext,
    ) => void | Promise<void>,
  ): () => void {
    return this.subscribe("clientbound", packet, handler);
  }
  /** Resolves once validated and accepted into the bounded local queue, before remote delivery. */
  async send<P extends PacketPath<S, "serverbound">>(
    packet: P,
    data: NoInfer<PacketData<S, "serverbound", P>>,
    options?: PacketSendOptions,
  ): Promise<void> {
    await request({
      op: "Send",
      registration_id: this.id,
      client_id: null,
      packet,
      data: this.payload(packet, data),
      delivery: delivery(options),
    });
  }
  protected override peerAlive(id: string): boolean {
    return this.peerId === id;
  }
  protected override receive(message: NetworkEvent): void {
    if (message.event === "stopped") return;
    if (message.event === "connected") {
      this.peerId = message.clientId;
      const info = (this.connectionState = Object.freeze(message.connection!));
      const handlers = [...this.connects];
      this.enqueue(message, () => invoke(handlers, info), this.id);
    } else if (message.event === "disconnected") {
      if (this.peerId !== message.clientId) return;
      this.peerId = undefined;
      this.connectionState = undefined;
      const handlers = [...this.disconnects];
      this.enqueue(message, () => invoke(handlers, message.reason ?? "disconnected"), this.id);
    } else {
      if (this.peerId !== message.clientId) return;
      const schema = packetSchema(this.specification, "clientbound", message.packet);
      const handlers = [...(this.handlers.get(message.packet) ?? [])];
      this.enqueue(
        message,
        () =>
          invoke(
            handlers,
            fromWire(schema, message.data),
            Object.freeze({ transport: message.transport ?? "stream" }),
          ),
        this.id,
      );
    }
  }
  override async close(): Promise<void> {
    await super.close();
    this.peerId = undefined;
    this.connectionState = undefined;
    this.connects.clear();
    this.disconnects.clear();
  }
}
export class ServerEndpoint<S extends States, D> extends Endpoint<S> {
  private peers = new Map<string, Peer<D>>();
  private connects = new Set<Handler>();
  private disconnects = new Set<Handler>();
  private listenerState: ServerListenerInfo | undefined;
  private stops = new Set<Handler>();
  get listening(): boolean {
    return this.listenerState !== undefined;
  }
  get listener(): ServerListenerInfo | undefined {
    return this.listenerState;
  }
  constructor(
    spec: SpecificationDefinition<S>,
    info: RegistrationInfo,
    private dataDefinition: StructDefinition<Fields>,
  ) {
    super(spec, info, "clientbound");
  }
  get clients(): readonly ClientHandle<D>[] {
    return Object.freeze([...this.peers.values()]);
  }
  getClient(id: string): ClientHandle<D> | undefined {
    return this.peers.get(id);
  }
  async listen(options: ServerListenOptions): Promise<ServerListenerInfo> {
    this.check();
    const info = await request({
      op: "Listen",
      registration_id: this.id,
      address: options.address,
      max_clients: options.maxClients ?? 128,
    });
    this.listenerState = Object.freeze(info);
    return this.listenerState!;
  }
  async listenSteam(options: SteamHostOptions = {}): Promise<SteamHostInfo> {
    this.check();
    const visibility = options.visibility ?? "private";
    if (visibility !== "private" && visibility !== "friends")
      throw new Error("Expected private or friends visibility");
    const info: SteamHostInfo = Object.freeze(
      await request({
        op: "ListenSteam",
        registration_id: this.id,
        max_clients: options.maxClients ?? 128,
        friends_only: visibility === "friends",
        virtual_port: options.virtualPort ?? 0,
      }),
    );
    this.listenerState = info;
    return info;
  }
  /** Opens Steam's invite picker. Invoke directly on a pointer or controller press. */
  async inviteSteam(): Promise<void> {
    this.check();
    await request({ op: "InviteSteam", registration_id: this.id });
  }
  /** Unexpected listener loss, such as a Steam account going offline. */
  onStopped(handler: (reason: string) => void | Promise<void>): () => void {
    this.check();
    this.stops.add(handler);
    return () => {
      this.stops.delete(handler);
    };
  }
  async stop(): Promise<void> {
    this.check();
    this.listenerState = undefined;
    await request({ op: "Stop", registration_id: this.id });
  }
  private checkClient(client: ClientHandle<D>): void {
    this.check();
    if (this.peers.get(client.id) !== client || !client.connected)
      throw new Error("ClientHandle does not belong to this server or is disconnected");
  }
  async disconnect(client: ClientHandle<D>, reason = "disconnected by server"): Promise<void> {
    this.checkClient(client);
    await request({ op: "Disconnect", registration_id: this.id, client_id: client.id, reason });
  }
  onConnect(handler: (client: ClientHandle<D>) => void | Promise<void>): () => void {
    this.check();
    this.connects.add(handler);
    return () => {
      this.connects.delete(handler);
    };
  }
  onDisconnect(
    handler: (client: ClientHandle<D>, reason: string) => void | Promise<void>,
  ): () => void {
    this.check();
    this.disconnects.add(handler);
    return () => {
      this.disconnects.delete(handler);
    };
  }
  on<P extends PacketPath<S, "serverbound">>(
    packet: P,
    handler: (
      data: PacketData<S, "serverbound", P>,
      client: ClientHandle<D>,
      context: PacketReceiveContext,
    ) => void | Promise<void>,
  ): () => void {
    return this.subscribe("serverbound", packet, handler);
  }
  encodePacket<P extends PacketPath<S, "clientbound">>(
    packet: P,
    data: NoInfer<PacketData<S, "clientbound", P>>,
  ): Promise<Uint8Array> {
    return this.encode(packet, data);
  }
  async validateClientData(data: NoInfer<D>): Promise<D> {
    this.check();
    const result = await request({
      op: "ValidateClientData",
      registration_id: this.id,
      data: toWire(this.dataDefinition.schema, data),
    });
    return fromWire(this.dataDefinition.schema, result);
  }
  async send<P extends PacketPath<S, "clientbound">>(
    client: ClientHandle<D>,
    packet: P,
    data: NoInfer<PacketData<S, "clientbound", P>>,
    options?: PacketSendOptions,
  ): Promise<void> {
    this.checkClient(client);
    await request({
      op: "Send",
      registration_id: this.id,
      client_id: client.id,
      packet,
      data: this.payload(packet, data),
      delivery: delivery(options),
    });
  }
  async broadcast<P extends PacketPath<S, "clientbound">>(
    packet: P,
    data: NoInfer<PacketData<S, "clientbound", P>>,
    options?: PacketSendOptions,
  ): Promise<void> {
    await request({
      op: "Broadcast",
      registration_id: this.id,
      packet,
      data: this.payload(packet, data),
      delivery: delivery(options),
    });
  }
  protected override peerAlive(id: string): boolean {
    return this.peers.get(id)?.connected ?? false;
  }
  override async close(): Promise<void> {
    await super.close();
    this.listenerState = undefined;
    this.stops.clear();
    for (const peer of this.peers.values()) peer.markDisconnected();
    this.peers.clear();
    this.connects.clear();
    this.disconnects.clear();
  }
  protected override receive(message: NetworkEvent): void {
    if (message.event === "stopped") {
      this.listenerState = undefined;
      void invoke([...this.stops], message.reason).catch(logError);
      return;
    }
    if (message.event === "connected") {
      if (this.peers.has(message.clientId)) throw new Error("Duplicate client connection event");
      const peer = new Peer<D>(
        message.clientId,
        this.id,
        message.data,
        this.dataDefinition,
        message.connection && Object.freeze(message.connection),
      );
      this.peers.set(peer.id, peer);
      const handlers = [...this.connects];
      this.enqueue(message, () => invoke(handlers, peer));
      return;
    }
    const peer = this.peers.get(message.clientId);
    if (!peer) return;
    if (message.event === "disconnected") {
      peer.markDisconnected();
      this.peers.delete(peer.id);
      const handlers = [...this.disconnects];
      this.enqueue(message, () => invoke(handlers, peer, message.reason ?? "disconnected"));
    } else {
      const schema = packetSchema(this.specification, "serverbound", message.packet);
      const handlers = [...(this.handlers.get(message.packet) ?? [])];
      this.enqueue(message, () =>
        invoke(
          handlers,
          fromWire(schema, message.data),
          peer,
          Object.freeze({ transport: message.transport ?? "stream" }),
        ),
      );
    }
  }
}
export type NetworkEvent =
  | { event: "stopped"; registrationId: string; reason: string }
  | {
      event: "connected";
      registrationId: string;
      clientId: string;
      data: unknown;
      eventId?: string;
      connection?: PeerConnectionInfo;
    }
  | { event: "disconnected"; registrationId: string; clientId: string; reason?: string }
  | {
      event: "packet";
      registrationId: string;
      clientId: string;
      packet: string;
      data: unknown;
      eventId?: string;
      transport?: DeliveryKind;
    };
export type HostNetworkEvent = import("../host-fields.ts").HostFields<NetworkEvent>;
export function handleEvent(message: HostNetworkEvent): void {
  endpoints.get(message.registration_id)?.(scriptFields(message));
}
export async function registerClientEndpoint<S extends States>(
  specification: SpecificationDefinition<S>,
): Promise<ClientEndpoint<S>> {
  if (_getMode() !== "client") throw new Error("registerClient requires client mode");
  if (!(specification instanceof SpecificationDefinition))
    throw new Error("Expected Network.Specification");
  const result = await request({
    op: "Register",
    side: "client",
    specification: hostOptions(specification.manifest),
    client_data: null,
  });
  return new ClientEndpoint(specification, scriptFields(result) as RegistrationInfo);
}
type ServerOptions<C extends StructDefinition<Fields>> = {
  clientData: C & import("../schema.ts").NetworkField;
  initialClientData: NoInfer<SchemaValue<C>>;
};
export async function registerServerEndpoint<S extends States, C extends StructDefinition<Fields>>(
  specification: SpecificationDefinition<S>,
  options: ServerOptions<C>,
): Promise<ServerEndpoint<S, SchemaValue<C>>> {
  if (_getMode() !== "server") throw new Error("registerServer requires server mode");
  return registerListener(specification, options, false);
}
export async function registerHostEndpoint<S extends States, C extends StructDefinition<Fields>>(
  specification: SpecificationDefinition<S>,
  options: ServerOptions<C>,
): Promise<ServerEndpoint<S, SchemaValue<C>>> {
  if (_getMode() !== "client") throw new Error("registerHost requires client mode");
  return registerListener(specification, options, true);
}
async function registerListener<S extends States, C extends StructDefinition<Fields>>(
  specification: SpecificationDefinition<S>,
  options: ServerOptions<C>,
  host: boolean,
): Promise<ServerEndpoint<S, SchemaValue<C>>> {
  if (
    !(specification instanceof SpecificationDefinition) ||
    !(options.clientData instanceof StructDefinition)
  )
    throw new Error("Expected specification and client-data struct");
  const result = await request({
    ...(host ? { op: "RegisterHost" } : { op: "Register", side: "server" }),
    specification: hostOptions(specification.manifest),
    client_data: {
      schema: hostOptions(options.clientData.schema),
      initial: toWire(options.clientData.schema, options.initialClientData),
    },
  });
  return new ServerEndpoint(
    specification,
    scriptFields(result) as RegistrationInfo,
    options.clientData,
  );
}
