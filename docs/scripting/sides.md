# Mod sides and script entries

The core mod declares which modes the project supports. Use `sides = ["client"]` for a standalone graphical application or `sides = ["server"]` for a dedicated server. [Editor previews](../EDITOR.md) check the chosen mode. Project checks and builds validate every mode declared by core.

The `[mod].sides` list defaults to both `client` and `server`. Inactive mods are removed before dependency validation. The `[script]` section may contain optional `entry`, `client` and `server` paths: a side entry overrides `entry`; without either, that mod has no script on that side. `Mods.all()` and `Mods.find(id)` expose only active mods, with `sides: RuntimeMode[]` and nullable script entry paths. `RuntimeMode` is exported as a public type.

A synchronous throw, unhandled rejection or budget trap logs a diagnostic and faults the affected VM. Other mods keep running and shutdown releases the remaining instances.
