# Physics Playground

From the repository root, run `cargo run -- --project games/physics_demo/whatever.wproject`,
or open `whatever.wproject` in the editor. The playground starts automatically. The scene authors the floor, bean,
camera, lighting, a Gate parent with frame/door, a disabled Base Cube and a Cube
Spawn Point marker. Initial cubes and `physicsdemo cubes [count]` clone that
base template, enable the clones and vary placement, rotation, scale and mass.
Move the marker in the editor to move the spawning region; change the template's
mesh/material/body settings to change all future cubes. No cube instances are prebaked.

- On a controller, move with the left stick, orbit with the right stick, click the left stick to sprint, and press the south face button to respawn.
- WASD walks; Shift sprints; mouse orbits; R respawns; Escape releases the mouse.
- `physicsdemo start [seed]` makes procedural placement repeatable when a seed is given.
- `physicsdemo cubes [count]` drops more cubes (default 12, maximum 200).
- `physicsdemo stop` removes the scene and restores the previous camera.

The door owns its revolute joint and connects to the frame through Connected Body.
Frame colliders explicitly attach to its shared body. Physics dimensions remain
independent of renderer scale. All gameplay and spawning behavior belongs to this mod.
The core mod adopts the project’s preloaded scene so the world is instantiated once.

The authored scene and behavior also run in the headless server integration tests.
To regenerate the OBJ meshes/shaders, run `bun tools/generate-physics-demo.ts`.
