# Script mixins

Preview a script in [Game Assets](../MODDING.md) and choose **Modify → Add
script mixin**. Studio reads the syntax tree without executing the script.
Pick a class method or top-level function. Choose **Before** (HEAD), **At the
end** (TAIL), **Every return** (RETURN) or **Wrap call**. **Create mixin**
opens a new tab with the matching selectors. When a declaration is available,
the template uses `@game` types for the selected call. Save your changes and
use **Check changes** to catch invalid selectors.

The compiler reads these decorators from exported, named classes in
`changes/mixin/<owner>/<script path>`. Use the marker names as written,
literal selectors and static handler methods. An empty class name targets
a named function declaration.

```ts
import { At, Inject, Mixin, type MixinContext } from "@whatever-engine/api";

@Mixin("Inventory")
export class StackLimit {
  @Inject("capacity", At.RETURN)
  static expand(ctx: MixinContext<unknown, { slot: number }, number>) {
    if (ctx.args.slot === 0) ctx.returnValue *= 2;
  }
}
```

`HeadContext<Self, Args, Result>` starts with an undefined return value. Wrappers and redirects expose `next()` and `original()`. Only cancellable boundary injections may cancel. Use `RedirectContext<Self, Args, Result>` for a call replacement.

`MixinContext<Self, Args, Result>` exposes `self`, live named parameters
in `args` and a writable `returnValue`. Use `{ cancellable: true }` on a
method boundary to enable `ctx.cancel(value?)`. Inject handlers run synchronously.

| Marker | Behavior |
|---|---|
| `@Inject(method, At.HEAD)` | Runs before the body, including before early returns. |
| `At.RETURN` | Runs at explicit returns and normal fallthrough. |
| `At.TAIL` | Runs at the final top-level return or final fallthrough. Early exits skip it. |
| `At.BEFORE_INVOKE`, `At.AFTER_INVOKE` | Select a call with `{ invoke: "this.compute" }`. The after hook can change its result. |
| `At.FIELD_READ`, `At.FIELD_WRITE` | Use `{ field: "this.speed" }` for a property read or the right-hand value of a simple assignment. |
| `At.CONSTANT` | Use `{ constant: 42 }` or a string literal to intercept a value. |
| `@Wrap(method)` | Return a replacement result or call `ctx.next()` to continue the wrapper chain. `ctx.original()` skips other wrappers and runs the instrumented body. |
| `@Redirect(method, { invoke: "this.compute" })` | Replace a call. `ctx.original()` evaluates the selected call with its original expressions. |

Use `WrapContext<Self, Args, Result>` for wrappers and `RedirectContext` for
redirects. Expression selectors and return hooks accept a zero-based `ordinal`.
Missing or ambiguous targets, overlapping edits and competing redirects fail
compilation. Generators and destructured parameters are unsupported. For
asynchronous logic use an async wrapper and return the promise from `next()`.

Hooks run in the target VM and use the target module's relative import directory.
Use `import type` with `@game/<owner>/<module>` for editor declarations.
Runtime imports follow the same rules as the target script. See the
[Prism example](../../games/coinwatch_prism/changes/mixin/core/scripts/ProjectileWeapon.ts).
