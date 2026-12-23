# `Physics`

Native Rapier 3D 0.36.1 runs on the simulation worker. Configure it with ordinary ECS
components; `Physics.body(reference)` binds operations without implicitly adding a body.
See [the full physics reference](../PHYSICS.md) for shapes, compound bodies, joint frames,
lifecycle, timing, all native option names and supported compile-time capabilities.

```ts
const ball = Scene.createEntity().move([0, 5, 0])
  .setComponent(Physics.RigidBody.dynamic({ ccd: true }))
  .setComponent(new Physics.Collider({ shape: Physics.Shape.sphere(0.5), mass: 2 }));
Physics.body(ball).applyImpulse([0, 3, 0]);
const state = Physics.body(ball).state();
```

Component constructors/factories:

- `new Physics.World(WorldOptions?)`: `core:physics_world`. `defaultWorld` is a lazy
  symbolic entity reference; `Physics.defaultWorld.resolve()` returns its real entity.
- `new Physics.RigidBody({ type?, ...BodyOptions })`, or factories `dynamic`, `fixed`,
  `kinematicPosition`, `kinematicVelocity`: `core:rigid_body`.
- `new Physics.Collider(ColliderOptions)`: `core:collider`. Omitted `body` means same
  entity; explicit body references create compound objects; `body: null` is standalone.
- `new Physics.Joint({ type?, ...JointOptions })`, or factories `fixed`, `revolute`,
  `prismatic`, `spherical`, `generic`: `core:joint` on an independent joint entity.
- Read-only views: `core:rigid_body_state` (`BodyState`) and `core:physics_status` (`Status`).
- `Physics.Shape`: `sphere`, `box`, `capsule`, `cylinder`, `cone`, `plane`, `convexHull`,
  `triMesh`, `compound`. All sizes are full dimensions; capsule height includes its caps.

`Physics.BodyHandle` operations return `this`: `applyImpulse`, `applyTorqueImpulse`,
`addForce`, `addTorque`, `resetForces`, `resetTorques`, `setLinearVelocity`,
`setAngularVelocity`, `teleport`, `setKinematicTarget`, `sleep`, `wake`.
Mutations execute immediately.
`body.state(): BodyState` selects state. Force/impulse options include world-space
`point` and `wake`. `setLinearVelocity` accepts selected axes to preserve the others.

For runtime collision meshes, call `entity.setColliderGeometry(vertices, indices, flags?)`
on an active standalone collider (`body: null`). Supply a packed XYZ `Float32Array`
of up to 65,536 vertices and a `Uint32Array` of up to 131,072 triangles. Native
Rapier triangle mesh flags default to zero. The new shape is visible to the next
query and both arrays may be reused. Invalid input leaves the last mesh intact.
The live override lasts until the collider is reconfigured or deactivated.
Component reads and scene saves retain the authored fallback shape.

`Physics.world(reference?)` returns a `WorldHandle` with
`castRay(origin, direction, RayOptions): RayHit | null`. Directions normalize;
options include distance, solidity, groups, native filter flags and body/collider exclusions.
`nonFixedBodies(): readonly Entity[]` lists the enabled dynamic and kinematic
bodies in this world, including sleeping bodies. Membership reflects prior
commands. The query returns entity references in ID order without fetching
component data for static bodies.

`intersectShape(position, shape, options?): ShapeHit | null` tests the full
shape at a world-space position and returns a single overlapping collider
and its body (or null for a standalone collider). A clear shape returns null.
`ShapeQueryOptions` supports an optional quaternion `rotation` and the same
query filters as a ray. See [physics queries](../PHYSICS.md).

`world.castShape(position, shape, translation, options?)` sweeps along a nonzero
displacement. A `CastHit` gives the collider and body, the fraction traversed,
distance, world-space point and surface normal. A miss returns null.
`CastOptions` adds `targetDistance` (0) and `stopAtPenetration` (true) to shape filters.

`world.moveCharacter(position, shape, translation, dt, options?)` queries Rapier's
kinematic controller. Use a capsule or other convex shape. Supply the intended
displacement including gravity, the timestep in seconds and shape query filters.
`CharacterOptions` supports `up` (+Y), `offset` (0.01 world units), `slide` (true),
`maxSlopeClimbAngle` and `minSlopeSlideAngle` (both π/4 radians), optional
`snapToGround` distance and optional `autostep` with `maxHeight`, `minWidth`
and `includeDynamicBodies` (false). Distances are positive absolute units.
The returned `CharacterMovement` contains the corrected `translation`, `grounded`,
`sliding` and collision `normals`. The caller applies motion and excludes its own
body or collider if present. Neither query advances simulation or pushes bodies.

Torque, reset and angular velocity commands accept `{ wake: false }` as well as a legacy boolean. Joints require `connectedBody`. Old `bodyB` inputs remain accepted.

`Physics.onEvent(handler)` returns an unsubscribe function and observes collision/force events after physics. The same events
are available through `Engine.on("physics", ({ event }) => ...)`. Enable events on colliders.

Public types under `Physics`: `Vec3`, `Quat`, `EntityInput`, `WorldOptions`, `BodyOptions`,
`ColliderOptions`, `JointOptions`, `IntegrationOptions`, `BodyRapierOptions`,
`ColliderRapierOptions`, `JointRapierOptions`, `ShapeData`, `BodyState`, `Status`, `Event`,
`RayHit`, `RayOptions`, `QueryFilter`, `ShapeHit`, `ShapeQueryOptions`, `Groups`, `MassProperties`, `Motor`, `Limits`, `JointAxis`,
`LockedAxis`, `CombineRule`, `MotorModel`. Runtime constants include `capabilities`,
`QueryFilterFlag`, `CollisionType`, `TriMeshFlag`, and the six component ID constants.

This build exposes 3D rigid-body physics with enhanced determinism and serial execution.
Compile-time limitations are explicit in `capabilities`; there are no soft-body ECS
components or synchronous JavaScript physics hooks. Collision/solver groups are native.

## Joint ownership

New joints belong on their first rigid body. Construct `Physics.Joint.fixed({
connectedBody: otherBody })` (or revolute/prismatic/spherical/generic) and attach it
to the owning body. Local A anchors describe the owner; B anchors describe the
connected body. Legacy bodyA/bodyB descriptors remain readable for older mods.
