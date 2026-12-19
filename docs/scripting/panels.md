# `BuiltInComponents.ScreenPanel`

`Scene.addScreenPanel(options?)` creates a `core:screen_panel` entity. Like
other native components it supports live edits, snapshots, cloning and
activation through the scene hierarchy. No camera or transform is required.
Studio and the players draw panels after camera effects, before diagnostics.
Panels are passive and leave input, focus and cursor capture to the game.

```ts
const bar = Scene.addScreenPanel({
  anchor: [0.5, 1], offset: [0, -32], size: [360, 48],
  background: [0.01, 0.01, 0.02, 0.9], padding: 10, text: "West wing",
});
const counter = Scene.addScreenPanel({
  size: [96, 48], anchor: [1, 0], align: "right", monospace: true,
}).setParent(bar);
const panel = counter.getComponent(BuiltInComponents.ScreenPanel);
if (panel) panel.text = "02 / 08";
```

Coordinates increase to the right and down. The viewport is 720 virtual
units high, with width determined by its aspect ratio. A direct panel parent
supplies local bounds and clips its descendants. Other entities only affect
activation. The anchor selects the same relative point on the child and its
container, then adds the offset. A half anchor centers that axis.

| ScreenPanelOptions | Default | Meaning |
|---|---|---|
| `anchor`, `offset` | `[0,0]`, `[0,0]` | Normalized pair clamped to 0–1, then displacement in virtual units |
| `size` | `[240,44]` | Outer width and height. Nonpositive dimensions hide the subtree |
| `text`, `fontSize`, `monospace` | empty, 18, false | Top-aligned, word-wrapped plain text. The painter handles up to 8192 characters and 512 rows |
| `align` | `"left"` | Horizontal alignment of each line, also `"center"` or `"right"` |
| `color`, `background`, `border` | white, transparent, white | Linear RGBA arrays in 0–1 with unpremultiplied alpha |
| `circle` | `false` | Draw the solid background and border as a centered circle using the shorter side as diameter. Ignores `backgroundEnd`. Text, child layout and clipping keep the rectangular bounds. |
| `cornerRadius` | 0 | Virtual units of rounding for rectangular fills, horizontal gradients and inside borders. Clamped to half the short side. Clip and hit bounds stay rectangular. |
| `paths`, `strokeWidth` | absent, 1 | Up to 32 open polylines with up to 128 normalized [x, y] points each. Coordinates clamp to 0 to 1. Lines use `color` and a width in virtual units. Repeat the first point to close a path. |
| `fillPaths` | false | Fill each path with `color` as a convex polygon. Supply at least three points in clockwise screen order. Filled paths ignore `strokeWidth`. |
| `borderWidth`, `padding` | 0, 8 | Inside border and additional text inset. Children use the full outer rectangle |
| `order` | 0 | Signed 32-bit integer. Higher values draw later among siblings, ties use entity index. All children draw above their parent inside its group |
| `surfaceScale` | 0 | Positive pixels per logical unit start a material surface on this entity |

## Panels on a moving surface

Attach a panel to a mesh or sprite and give its root a positive
`surfaceScale`. The whole panel subtree becomes the entity's texture at
group 1, binding 0, with a linear sampler at binding 1. UV (0, 0) is top left.
Use the shader's UV mapping to wrap the UI onto a curved or animated mesh.
A mesh with several materials receives the same texture on every primitive.
Use a separate child mesh for a page or a display inset. Sprites still require
a valid original texture. Removing the panel restores the original material.

```ts
const page = Scene.spawnMesh("demo://page.glb", "demo://ink.wgsl", [0, 1, 0]);
page.setComponent(new BuiltInComponents.ScreenPanel({
  size: [400, 600], surfaceScale: 2, background: [0.9, 0.8, 0.6, 1],
}));
const date = Scene.addScreenPanel({
  offset: [24, 32], size: [352, 48], text: "Monday", color: [0.1, 0.1, 0.1, 1],
}).setParent(page);
date.getComponent(BuiltInComponents.ScreenPanel)!.text = "Tuesday";
```

The root fills its own logical size, independent of screen dimensions and
root offset or anchor. Child layout, clipping, fonts and sibling order work
as on screen. Nested surface roots start their own layers. The surface only
appears in the scene, with normal depth, camera effects and entity transforms.
Input and picking remain game-owned. The texture is cleared to transparent,
with egui's premultiplied gamma colour read through an sRGB view. Use an opaque
background for printed pages. Content changes repaint the target. Moving the
mesh reuses its existing texture. The renderer scales the longest edge to at
most 4096 pixels and admits up to 32 active surfaces and 12 megapixels per
scene in entity index order. Oversize or unavailable targets fall back to the
mesh or sprite material and never leak onto the HUD.

## Fonts and gradients

`ScreenPanel` accepts a VFS `font` path to TTF or OTF, `letterSpacing` in
virtual units, and an optional RGBA `backgroundEnd` for a horizontal
gradient from background. Each egui context attempts up to 24 different
font paths, each at most 8 MiB. The usual proportional or monospace
typeface draws while a font loads or when unavailable.
