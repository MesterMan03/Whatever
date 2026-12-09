import { Network } from "@whatever-engine/api";

const T = Network.Type;
const lane = T.VarInt.with({ min: 0, max: 4 });
const seat = T.VarInt.with({ min: 0, max: 1 });
const pilot = Network.Struct({ online: T.Bool, lane, score: T.VarInt.with({ min: 0 }) });
export const protocol = Network.Specification("core:lane_duel", {
  duel: {
    serverbound: {
      move: Network.Packet({ right: T.Bool }),
      fire: Network.Packet({}),
    },
    clientbound: {
      welcome: Network.Packet({ seat }),
      state: Network.Packet({ cyan: pilot, amber: pilot }),
      beam: Network.Packet({ shot: T.VarInt, seat, lane, hit: T.Bool }),
    },
  },
});
export type Pilot = Network.Infer<typeof pilot>;
