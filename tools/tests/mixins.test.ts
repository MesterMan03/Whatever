import { expect, test } from "bun:test";
import { mixinTargets, weave } from "../../runtime/compiler/mixins.ts";

test("Studio shows only callable selectors, flags unsupported hooks and never runs initializers", () => {
  const targets = mixinTargets(
    "lib.ts",
    `
    throw Error("do not run");
    async function run(n:number){function hidden(){}}
    export function count():number{return 1}
    export class Bag {
      tick(this:Bag, dt:number) {}
      private *next() {}
      split({n}:{n:number}) {}
    }
    class Dupe { go(){} go(){} }`,
  );
  expect(targets.map((t) => [t.target, t.method, t.args, t.typed])).toEqual([
    ["", "run", ["n"], false],
    ["", "count", [], true],
    ["Bag", "tick", ["dt"], true],
    ["Bag", "next", [], false],
    ["Bag", "split", ["{n}"], true],
    ["Dupe", "go", [], false],
  ]);
  expect(targets.filter((t) => !t.reason).map((t) => t.method)).toEqual(["run", "count", "tick"]);
});

// Execute generated targets with test callbacks. The Prism test also exercises
// the real decorator modules through the embedded compiler on both loaders.
function fixture(body: string, hooks: string[], callbacks: Record<string, Function>[]) {
  const files: Record<string, string> = {
    "unit.ts": `class Unit { value=4; add(n){return n+1} run(n){${body}} }`,
  };
  hooks.forEach(
    (hook, i) =>
      (files["__whatever_hooks__/" + i + "/test/unit.ts"] =
        `@Mixin("Unit") export class Hooks {${hook}}`),
  );
  const output = weave(files)["unit.ts"].replace(/^import .*$/gm, "");
  const create = new Function(
    ...hooks.map((_, i) => "__whateverMixin" + i),
    output + ";return new Unit()",
  );
  return create(...callbacks.map((Hooks) => ({ Hooks })));
}
test("the compiler diagnoses missing selectors and options for a different hook", () => {
  for (const [marker, reason] of [
    ['@Inject("run", At.BEFORE_INVOKE)', "requires invoke"],
    ['@Inject("run", At.FIELD_WRITE, {invoke:"this.add"})', "requires field"],
    ['@Inject("run", At.CONSTANT, {constant:true})', "requires constant"],
    ['@Inject("run", At.HEAD, {ordinal:0})', "invalid ordinal"],
    ['@Inject("run", At.RETURN, {field:"this.value"})', "unexpected option"],
    ['@Redirect("run", {invoke:""})', "requires invoke"],
  ] as const) {
    expect(() => fixture("return this.add(n);", [marker + " static h(ctx){}"], [{}])).toThrow(reason);
  }
});
test("HEAD mutates named arguments, can cancel and preserves early returns", () => {
  const unit = fixture(
    "if(n<0)return -1;return n*2;",
    [
      '@Inject("run",At.HEAD,{cancellable:true}) static h(c){} @Inject("run",At.RETURN) static r(c){} @Inject("run",At.TAIL) static t(c){}',
    ],
    [
      {
        h(c: any) {
          if (!c.args.n) c.cancel(90);
          else c.args.n += 1;
        },
        r(c: any) {
          c.returnValue++;
        },
        t(c: any) {
          c.returnValue *= 2;
        },
      },
    ],
  );
  expect(unit.run(0)).toBe(90);
  expect(unit.run(-3)).toBe(0);
  expect(unit.run(3)).toBe(18);
});
test("wrap chains, field writes, constants and before/after invoke selectors", () => {
  let count = 0;
  const unit = fixture(
    "this.value=n; const v=this.add(n); return v+this.value+3;",
    [
      '@Wrap("run") static w(c){} @Inject("run",At.FIELD_WRITE,{field:"this.value"}) static f(c){} @Inject("run",At.CONSTANT,{constant:3}) static k(c){}',
      '@Wrap("run") static w(c){} @Inject("run",At.BEFORE_INVOKE,{invoke:"this.add"}) static b(c){} @Inject("run",At.AFTER_INVOKE,{invoke:"this.add"}) static a(c){}',
    ],
    [
      {
        w: (c: any) => c.next() * 2,
        f(c: any) {
          c.returnValue *= 2;
        },
        k(c: any) {
          c.returnValue = 4;
        },
      },
      {
        w: (c: any) => c.next() + 1,
        b() {
          count++;
        },
        a(c: any) {
          c.returnValue += 5;
        },
      },
    ],
  );
  expect(unit.run(2)).toBe((8 + 4 + 4 + 1) * 2);
  expect(count).toBe(1);
});
test("redirects select individual occurrences and reject conflicts and missing targets", () => {
  const body = "this.add(1);return this.add(n);";
  const redirect = '@Redirect("run",{invoke:"this.add",ordinal:1}) static r(c){}';
  const hook = { r: (c: any) => c.original() + 10 };
  expect(fixture(body, [redirect], [hook]).run(1)).toBe(12);
  expect(() => fixture(body, [redirect, redirect], [hook, hook])).toThrow("Conflicting redirects");
  expect(() => fixture("return 1;", [redirect], [hook])).toThrow("no matching");
});
test("argument setters preserve parameters named v and reject invalid cancellation", () => {
  const output = weave({
    "target.ts": "function run(v){return v}",
    "__whatever_hooks__/0/mod/target.ts":
      '@Mixin("") export class Hook { @Inject("run", At.HEAD) static h(c){} }',
  })["target.ts"].replace(/^import .*$/gm, "");
  const run = new Function("__whateverMixin0", output + ";return run")({
    Hook: {
      h(c: any) {
        c.args.v = 9;
      },
    },
  });
  expect(run(2)).toBe(9);
  expect(() =>
    fixture(
      "return this.add(n);",
      ['@Inject("run", At.AFTER_INVOKE,{invoke:"this.add",cancellable:true}) static h(c){}'],
      [{}],
    ),
  ).toThrow("cancellation requires");
});
