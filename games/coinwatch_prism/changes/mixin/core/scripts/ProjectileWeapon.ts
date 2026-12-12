import {
  At,
  Console,
  Engine,
  Inject,
  Input,
  Mixin,
  type MixinContext,
  Physics,
  Wrap,
  type WrapContext,
} from "@whatever-engine/api";
import { emit, playing, resolve, run } from "./session.ts";
import type { ShotOptions } from "@game/core/scripts/ProjectileWeapon";

const controls = Input.defineActions({
  swap: Input.button(Input.key("KeyQ"), Input.padButton("west")),
});
let beam = false;
function swap() {
  beam = !beam;
  return beam ? "Prism · hitscan" : "Pulse · projectile";
}

@Mixin("ProjectileWeapon")
export class Selector {
  @Inject("tick", At.HEAD)
  static switchMode() {
    if (controls.swap.wasPressed) Engine.log("info", swap());
  }
}

// A top-level function target, shared by live input and Coinwatch's console playtests.
@Mixin("")
export class Prism {
  @Inject("weaponName", At.RETURN)
  static label(ctx: MixinContext<unknown, {}, string>) {
    const key = controls.swap.prompt()?.label ?? "Q";
    ctx.returnValue = `${beam ? "PRISM" : ctx.returnValue}  /  ${key} SWITCH`;
  }

  @Wrap("fireProjectile")
  static async fire(ctx: WrapContext<unknown, { options: ShotOptions }, Promise<void>>) {
    if (!beam) return ctx.next();
    const shot = ctx.args.options;
    const world = resolve(shot.world);
    if (!world || !playing(shot.session)) return;
    const generation = run(shot.session)?.generation;
    emit(shot.session, { type: "fired" });
    const hit = await Physics.world(world).castRay(shot.origin, shot.direction, {
      maxDistance: shot.range,
      excludeBody: resolve(shot.owner) ?? undefined,
      flags: Physics.QueryFilterFlag.EXCLUDE_SENSORS,
    });
    if (!playing(shot.session) || run(shot.session)?.generation !== generation) return;
    if (hit)
      emit(shot.session, {
        type: "damage",
        target: hit.body?.id ?? hit.collider.id,
        amount: shot.damage,
      });
    emit(shot.session, {
      type: "projectileEnd",
      distance: hit?.distance ?? shot.range,
      reason: hit ? "collider" : "range",
    });
  }
}
Console.register({ name: "prism", description: "Switch Coinwatch weapon (Q / X)", handler: swap });
