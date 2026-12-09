import { Console, Engine, Input, Network } from "@whatever-engine/api";
import { colors, createArena } from "./arena.ts";
import { protocol } from "./protocol.ts";
import { defaultServer } from "./settings.ts";

Engine.on("init", async () => {
  const arena = createArena();
  const client = await Network.registerClient(protocol);
  let address = defaultServer;
  let joining = false;
  let seat: number | undefined;
  let lastScore = "";
  client.on("duel.welcome", (p) => {
    seat = p.seat;
    Engine.log("info", `Lane Duel welcomed as ${colors[seat]}`);
  });
  client.on("duel.state", ({ cyan, amber }) => {
    const pilots = [cyan, amber];
    arena.state(pilots);
    const online = pilots.filter((p) => p.online).length;
    const score = `${online}/2 online; score ${cyan.score}-${amber.score}`;
    if (score !== lastScore) Engine.log("info", `Lane Duel ${score}`);
    lastScore = score;
    if (seat !== undefined)
      arena.status(
        `You are ${colors[seat]}   ·   ${online === 2 ? "Line up and fire" : "Waiting for opponent"}`,
      );
  });
  client.on("duel.beam", (p) => {
    arena.beam(p.seat, p.lane);
    Engine.log(
      "info",
      `Lane Duel received shot=${p.shot} seat=${p.seat} lane=${p.lane} hit=${p.hit}`,
    );
  });
  client.onDisconnect((reason) => {
    seat = undefined;
    lastScore = "";
    arena.clear();
    arena.status("Disconnected   ·   Space / A to rejoin");
    Engine.log("info", `Lane Duel disconnected: ${reason}`);
  });
  const join = async (target: string) => {
    if (joining) return;
    joining = true;
    address = target;
    try {
      if (client.connected) await client.disconnect();
      arena.status(`Joining ${address}`);
      await client.connect({ address, trust: "tofu" });
    } catch (e) {
      arena.status("Join failed   ·   Space / A to retry");
      Engine.log("warn", `Lane Duel join ${address}: ${e}`);
    } finally {
      joining = false;
    }
  };
  Console.register({
    name: "duel",
    description: "Lane Duel connection",
    subcommands: [
      {
        name: "join",
        args: [{ name: "address", type: "string", required: true }],
        handler: async ({ address }) => {
          await join(String(address));
          return client.connected ? "Connected" : "Could not connect";
        },
      },
    ],
  });
  const input = Input.defineActions({
    left: Input.button(Input.key("KeyA"), Input.key("ArrowLeft"), Input.padButton("dpadLeft")),
    right: Input.button(Input.key("KeyD"), Input.key("ArrowRight"), Input.padButton("dpadRight")),
    fire: Input.button(
      Input.key("Space"),
      Input.padButton("rightTrigger"),
      Input.padButton("south"),
    ),
  });
  Engine.on("tick", async ({ delta_seconds }) => {
    arena.tick(delta_seconds);
    const fire = input.fire.wasPressed;
    if (!client.connected) {
      if (fire) await join(address);
      return;
    }
    if (seat === undefined) return;
    const left = input.left.wasPressed,
      right = input.right.wasPressed;
    if (left !== right) await client.send("duel.move", { right });
    if (fire) await client.send("duel.fire", {});
  });
  await join(address);
});
