import { Engine, Network } from "@whatever-engine/api";
import { protocol, type Pilot } from "./protocol.ts";
import { port } from "./settings.ts";

Engine.on("init", async () => {
  const server = await Network.registerServer(protocol, {
    clientData: Network.Struct({}),
    initialClientData: {},
  });
  const empty = (): Pilot => ({ online: false, lane: 2, score: 0 });
  const pilots = [empty(), empty()];
  const seats = new Map<string, number>();
  const nextMove = [0, 0];
  const nextShot = [0, 0];
  let tick = 0;
  let shots = 0;
  Engine.on("tick", ({ tick_number }) => {
    tick = tick_number;
  });
  const publish = () => server.broadcast("duel.state", { cyan: pilots[0], amber: pilots[1] });

  server.onConnect(async (peer) => {
    const seat = pilots.findIndex((p) => !p.online);
    if (seat < 0) {
      await server.disconnect(peer, "Arena full");
      return;
    }
    seats.set(peer.id, seat);
    pilots[seat].online = true;
    nextMove[seat] = nextShot[seat] = 0;
    await server.send(peer, "duel.welcome", { seat });
    await publish();
    Engine.log("info", `Lane Duel joined seat=${seat} online=${seats.size}`);
  });
  server.onDisconnect(async (peer) => {
    const seat = seats.get(peer.id);
    if (seat === undefined) return;
    seats.delete(peer.id);
    // Each new pairing starts a fresh duel.
    for (const p of pilots) {
      p.score = 0;
      p.lane = 2;
    }
    pilots[seat].online = false;
    await publish();
  });
  server.on("duel.move", async ({ right }, peer) => {
    const seat = seats.get(peer.id);
    if (seat === undefined || tick < nextMove[seat]) return;
    nextMove[seat] = tick + 6;
    const p = pilots[seat];
    const lane = Math.max(0, Math.min(4, p.lane + (right ? 1 : -1)));
    if (p.lane === lane) return;
    p.lane = lane;
    await publish();
  });
  server.on("duel.fire", async (_, peer) => {
    const seat = seats.get(peer.id);
    if (seat === undefined || seats.size !== 2 || tick < nextShot[seat]) return;
    nextShot[seat] = tick + 24;
    const p = pilots[seat];
    const hit = p.lane === pilots[1 - seat].lane;
    if (hit) p.score++;
    const shot = ++shots;
    Engine.log(
      "info",
      `Lane Duel shot=${shot} seat=${seat} lane=${p.lane} hit=${hit} score=${p.score}`,
    );
    await server.broadcast("duel.beam", { shot, seat, lane: p.lane, hit });
    if (hit) await publish();
  });
  const listener = await server.listen({ address: `0.0.0.0:${port}`, maxClients: 2 });
  Engine.log("info", `Lane Duel listening on ${listener.address}`);
});
