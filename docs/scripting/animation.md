# Animation and pose constraints

`new Skeleton(joints)` takes an ordered array of `RigJoint` records. A joint has
a unique name, an optional parent name earlier in the list, a local position
and optional xyzw unit rotation and scale. The bind pose is `rig.rest`.
`rig.pose(source?)` makes independent writable local transforms. Use
`rig.evaluate(pose, world?)` for all composed transforms or
`rig.socket(pose, name, world?)` for a single attachment. Treat results as
read-only. When world is omitted the result is in model coordinates.

`new AnimationController(rig, clips)` takes a record of named `AnimationClip`
values. Duration, time, fades and deltas are seconds. A clip has positive
`duration`, optional `loop`, `tracks` mapping joint names to ordered keys
with time and optional position, rotation and scale, optional ordered
`markers` with name and time, and an optional `sample(pose, seconds, rig)`
callback. Missing key channels use the bind transform. Translations and
scales interpolate linearly. Rotations use the short arc. A procedural
sample can edit the keyed local pose. Clip data can be shared across instances.

- `play(name, { layer, mask, weight, fade, speed, start, restart }?)` selects
  a clip on the default base layer or a named layer. Layers override in
  creation order on the selected joint names, with weights from zero to one.
  Re-selecting the same clip preserves its time unless restart is true.
- `update(dt)` advances non-negative playheads and returns the composed
  `controller.pose`. This is a fresh writable pose. Procedural edits such as foot
  placement leave the sampled layers, later fades and bind pose intact.
  `controller.markers` contains crossings in the interval
  (previous, current], including loop number and layer. Use times above zero.
  Each layer is bounded to 4096 loops per call. Fading out stops markers.
- `seek(seconds, layer?)` skips events. `update(0)` samples immediately.
  `status(layer?)` returns the clip name, time and finished flag or null.
  `stop(layer?, fade?)` releases a layer. `reset()` clears all state.
- After sampling, `rig.aim(pose, name, localAxis, target, weight?, maxDegrees?)`
  and `rig.twoBone(pose, end, {target, pole, bend?, orientation?, weight?})`
  edit the pose. Use model coordinates for target, pole and desired end
  rotation. The analytic solver rotates the two ancestors of the end joint
  and reports position, residual distance and reached. Bend limits are
  minimum and maximum degrees from straight. Unreachable goals clamp
  without stretching the links. Use uniform chain scales for rigid links.
- `PoseMath` exposes dot, cross, plus, minus, multiply, scale, length,
  unit, lerp, inverse, normalize, combine, euler (degrees), rotate, between,
  slerp, compose and mix for `Point3`, `Rotation4` and `JointPose`.

For rendering, author transforms named for the glTF skin joints under the
mesh renderer, typically as a prefab hierarchy. Copy the sampled local
transforms onto those entities. The ordinary CPU vertex stream supports
JOINTS_0 and WEIGHTS_0 with up to four influences, inverse bind matrices,
normals and shadows. Matching is per drawable, stops at nested mesh roots
and uses the displayed interpolated pose. A missing or ambiguous binding,
an unsupported influence set or a shader requesting GPU instancing retains
static geometry. Bind-pose bounds never cull animated vertices. The runtime
samples mod-supplied tracks. Embedded glTF animation clips are not imported.
