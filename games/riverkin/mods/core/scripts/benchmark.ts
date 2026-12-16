import { Engine, Orchestra } from "@whatever-engine/api";
import { Valley } from "./world.ts";
import { parallel, local, type Reading } from "./scheduler.ts";
import type { Plan } from "./brain.ts";
Engine.on("init", async () => {
  try {
    if (!Orchestra.available) throw Error("Native player required");
    for (const people of [100, 400, 800]) {
      const world = new Valley();
      for (let i = 0; i < people / 100; i++) world.populate();
      let previous: Plan[] = [];
      for (let round = -2; round < 24; round++) {
        if (round === 12) world.skip();
        const snap = world.snapshot();
        let a: Plan[] = [],
          b: Plan[] = [],
          inline: Reading | undefined,
          workers: Reading | undefined;
        for (const mode of round % 2 === 0 ? [0, 1] : [1, 0]) {
          if (mode === 0)
            local(snap, (plans, info) => {
              a = plans;
              inline = info;
            });
          else
            await new Promise<void>((ok, fail) => {
              parallel(
                snap,
                (plans, info) => {
                  b = plans;
                  workers = info;
                  ok();
                },
                fail,
              );
            });
        }
        if (JSON.stringify(a) !== JSON.stringify(b)) throw Error("Decision mismatch at " + round);
        if (round >= 0)
          Engine.log(
            "info",
            "RIVER_PAIR " + JSON.stringify({ people, round, inline: inline!.main, ...workers }),
          );
        world.advance(previous);
        previous = a;
      }
    }
    Engine.log("info", "RIVER_COMPLETE");
  } catch (error) {
    Engine.log("error", "RIVER_FAILED " + String(error));
  }
});
