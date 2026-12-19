//! Mod-owned panels for the screen and material surfaces. Painting never reserves input or alters a camera.
use crate::ecs::{ScreenPanel, TextAlign, World};
use egui::{Color32, FontId, Painter, Rect, Rgba, Stroke, StrokeKind, pos2, vec2};

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    rect: Rect,
    clip: Rect,
}

impl Frame {
    fn child(self, panel: &ScreenPanel, scale: f32) -> Option<Frame> {
        let size = egui::Vec2::from(panel.size) * scale;
        if size.x <= 0. || size.y <= 0. || !size.is_finite() {
            return None;
        }
        let anchor = egui::Vec2::from(panel.anchor).clamp(egui::Vec2::ZERO, vec2(1., 1.));
        let min = self.rect.min
            + (self.rect.size() - size) * anchor
            + egui::Vec2::from(panel.offset) * scale;
        let rect = Rect::from_min_size(min, size);
        let clip = rect.intersect(self.clip);
        (rect.is_finite() && clip.is_positive()).then_some(Frame { rect, clip })
    }
}

/// A panel and all its children form one stacking group. Compute child
/// anchors from the full rect, even when only part of its parent is visible.
fn visit(
    world: &World,
    viewport: Rect,
    clip: Rect,
    mut paint: impl FnMut(u32, &ScreenPanel, Frame, f32),
) {
    if world.screen_panels.is_empty() || !viewport.is_positive() || !viewport.is_finite() {
        return;
    }
    let scale = viewport.height() / 720.;
    let root = Frame {
        rect: viewport,
        clip: viewport.intersect(clip),
    };
    let stack: Vec<_> = world
        .screen_panels
        .keys()
        .filter_map(|&idx| {
            if world.screen_panels[&idx].surface_scale > 0. {
                return None;
            }
            if world
                .parents
                .get(&idx)
                .is_some_and(|p| world.screen_panels.contains_key(&p.index))
            {
                return None;
            }
            let id = world.allocator.live_id(idx)?;
            world.is_active(&id).then_some((idx, root))
        })
        .collect();
    walk(world, stack, scale, &mut paint);
}

fn walk(
    world: &World,
    mut stack: Vec<(u32, Frame)>,
    scale: f32,
    mut paint: impl FnMut(u32, &ScreenPanel, Frame, f32),
) {
    let key = |&(idx, _): &(u32, Frame)| std::cmp::Reverse((world.screen_panels[&idx].order, idx));
    stack.sort_unstable_by_key(key);
    while let Some((idx, parent)) = stack.pop() {
        let panel = &world.screen_panels[&idx];
        let frame = if panel.surface_scale > 0. {
            parent
        } else if let Some(frame) = parent.child(panel, scale) {
            frame
        } else {
            continue;
        };
        paint(idx, panel, frame, scale);
        if let Some(children) = world.children.get(&idx) {
            let from = stack.len();
            stack.extend(children.iter().filter_map(|&i| {
                (world
                    .screen_panels
                    .get(&i)
                    .is_some_and(|p| p.surface_scale <= 0.)
                    && !world.disabled.contains(&i))
                .then_some((i, frame))
            }));
            stack[from..].sort_unstable_by_key(key);
        }
    }
}

fn color([r, g, b, a]: [f32; 4]) -> Color32 {
    Rgba::from_rgba_unmultiplied(
        r.clamp(0., 1.),
        g.clamp(0., 1.),
        b.clamp(0., 1.),
        a.clamp(0., 1.),
    )
    .into()
}

/// A panel pass always resolves its mod fonts, regardless of the host.
/// Prepare before Context::run so new fonts work on their very first frame.
pub struct ScreenPanels<'a> {
    world: &'a World,
}

impl<'a> ScreenPanels<'a> {
    pub fn prepare(ctx: &egui::Context, world: &'a World, vfs: &dyn crate::vfs::Vfs) -> Self {
        prepare_panel_fonts(ctx, world, vfs);
        Self { world }
    }

    pub fn draw(&self, painter: &Painter, viewport: Rect) {
        draw_screen_panels(painter, viewport, self.world);
    }
}

/// Add each requested VFS family once per egui context. An invalid mod font
/// must never reach egui's infallible font constructor. Limit the number and
/// size of fonts retained across scene changes.
fn prepare_panel_fonts(ctx: &egui::Context, world: &World, vfs: &dyn crate::vfs::Vfs) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    if world.screen_panels.is_empty() {
        return;
    }
    let id = egui::Id::new("whatever.panel.families");
    let new = ctx.data_mut(|d| {
        let seen = d.get_temp_mut_or_default::<std::collections::HashSet<String>>(id);
        let mut pending = Vec::new();
        for p in world.screen_panels.values() {
            if seen.len() >= 24 {
                break;
            }
            if !p.font.is_empty() && p.font.len() <= 512 && !seen.contains(&p.font) {
                seen.insert(p.font.clone());
                pending.push(p.font.clone());
            }
        }
        pending
    });
    for path in new {
        let Some(file) = crate::vfs::VfsPath::parse(&path) else {
            continue;
        };
        let Ok(bytes) = vfs.read(&file) else {
            tracing::warn!("missing panel font {path}");
            continue;
        };
        if bytes.len() > 8 * 1024 * 1024 || ab_glyph::FontRef::try_from_slice(&bytes).is_err() {
            tracing::warn!("invalid panel font {path}");
            continue;
        }
        ctx.add_font(FontInsert {
            name: path.clone(),
            data: egui::FontData::from_owned(bytes),
            families: vec![InsertFontFamily {
                family: egui::FontFamily::Name(path.into()),
                priority: FontPriority::Highest,
            }],
        });
    }
}

/// Render at 720 virtual units per viewport height, after camera effects
/// and before the host's developer overlays. Coordinates increase right/down.
fn draw_screen_panels(painter: &Painter, viewport: Rect, world: &World) {
    if world.screen_panels.is_empty() {
        return;
    }
    let families = painter.ctx().fonts(|fonts| fonts.families());
    visit(
        world,
        viewport,
        painter.clip_rect(),
        |_, panel, frame, scale| {
            paint_panel(painter, &families, panel, frame, scale);
        },
    );
}

// Interpolate the two edge colours across the rounded silhouette. Only
// rounded gradients need a custom mesh. Solid rectangles use egui's AA.
fn gradient(painter: &Painter, rect: Rect, radius: f32, left: Color32, right: Color32) {
    let mut mesh = egui::Mesh::default();
    if radius <= 0. {
        mesh.colored_vertex(rect.left_top(), left);
        mesh.colored_vertex(rect.right_top(), right);
        mesh.colored_vertex(rect.right_bottom(), right);
        mesh.colored_vertex(rect.left_bottom(), left);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
    } else {
        let shade = |x: f32| {
            let t = ((x - rect.left()) / rect.width()).clamp(0., 1.);
            let lerp = |a: u8, b: u8| ((1. - t) * a as f32 + t * b as f32).round() as u8;
            Color32::from_rgba_premultiplied(
                lerp(left.r(), right.r()),
                lerp(left.g(), right.g()),
                lerp(left.b(), right.b()),
                lerp(left.a(), right.a()),
            )
        };
        let centers = rect.shrink(radius);
        let corners = [
            centers.right_bottom(),
            centers.left_bottom(),
            centers.left_top(),
            centers.right_top(),
        ];
        let aa = (1. / painter.ctx().pixels_per_point()).min(radius);
        let steps = (radius.sqrt().ceil() as usize * 2).clamp(4, 24);
        let count = (steps + 1) * 4;
        mesh.colored_vertex(rect.center(), shade(rect.center().x));
        for (i, corner) in corners.into_iter().enumerate() {
            for j in 0..=steps {
                let angle = std::f32::consts::FRAC_PI_2 * (i as f32 + j as f32 / steps as f32);
                let d = egui::Vec2::angled(angle);
                let p = corner + d * (radius - aa * 0.5);
                mesh.colored_vertex(p, shade(p.x));
                mesh.colored_vertex(p + d * aa, Color32::TRANSPARENT);
            }
        }
        for i in 0..count {
            let a = 1 + (2 * i) as u32;
            let b = 1 + (2 * ((i + 1) % count)) as u32;
            mesh.add_triangle(0, a, b);
            mesh.add_triangle(a, a + 1, b);
            mesh.add_triangle(b, a + 1, b + 1);
        }
    }
    painter.add(mesh);
}

fn paint_panel(
    painter: &Painter,
    families: &[egui::FontFamily],
    panel: &ScreenPanel,
    frame: Frame,
    scale: f32,
) {
    let painter = painter.with_clip_rect(frame.clip);
    let rect = frame.rect;
    let half = rect.width().min(rect.height()) * 0.5;
    let border = (panel.border_width * scale).clamp(0., half);
    let radius = (panel.corner_radius * scale).clamp(0., half);
    if panel.circle {
        painter.circle(
            rect.center(),
            half - border * 0.5,
            color(panel.background),
            Stroke::new(border, color(panel.border)),
        );
    } else if let Some(end) = panel.background_end {
        gradient(&painter, rect, radius, color(panel.background), color(end));
    } else if panel.background[3] > 0. {
        painter.rect_filled(rect, radius, color(panel.background));
    }
    if !panel.circle && border > 0. && panel.border[3] > 0. {
        painter.rect_stroke(
            rect,
            radius,
            Stroke::new(border, color(panel.border)),
            StrokeKind::Inside,
        );
    }
    if !panel.paths.is_empty()
        && (panel.fill_paths || panel.stroke_width > 0.)
        && panel.color[3] > 0.
    {
        let stroke = Stroke::new(
            (panel.stroke_width * scale).min(half * 2.),
            color(panel.color),
        );
        for path in panel.paths.iter().take(32) {
            let points: Vec<_> = path
                .iter()
                .take(128)
                .filter_map(|&[x, y]| {
                    let p = rect.min
                        + vec2(
                            x.clamp(0., 1.) * rect.width(),
                            y.clamp(0., 1.) * rect.height(),
                        );
                    p.is_finite().then_some(p)
                })
                .collect();
            if panel.fill_paths && points.len() >= 3 {
                painter.add(egui::Shape::convex_polygon(
                    points,
                    color(panel.color),
                    Stroke::NONE,
                ));
            } else if !panel.fill_paths && points.len() >= 2 {
                painter.add(egui::Shape::line(points, stroke));
            }
        }
    }
    let inner = rect.shrink(border + (panel.padding * scale).max(0.));
    let visible = inner.intersect(frame.clip);
    if panel.text.is_empty() || panel.color[3] <= 0. || !visible.is_positive() {
        return;
    }
    let font_size = (panel.font_size * scale).clamp(1., 512.);
    let font = if let Some(family) = families
        .iter()
        .find(|f| matches!(f,egui::FontFamily::Name(n) if n.as_ref()==panel.font.as_str()))
    {
        FontId::new(font_size, family.clone())
    } else if panel.monospace {
        FontId::monospace(font_size)
    } else {
        FontId::proportional(font_size)
    };
    let ink = color(panel.color);
    let text: String = panel.text.chars().take(8192).collect();
    let mut job = egui::text::LayoutJob::simple(text, font, ink, inner.width());
    for section in &mut job.sections {
        section.format.extra_letter_spacing =
            (panel.letter_spacing * scale).clamp(-font_size * 0.25, font_size);
    }
    job.wrap.max_rows = ((inner.height() / font_size).ceil() as usize).clamp(1, 512);
    job.wrap.overflow_character = None;
    let (x, align) = match panel.align {
        TextAlign::Left => (inner.left(), egui::Align::Min),
        TextAlign::Center => (inner.center().x, egui::Align::Center),
        TextAlign::Right => (inner.right(), egui::Align::Max),
    };
    job.halign = align;
    let galley = painter.layout_job(job);
    let origin = pos2(x, inner.top());
    painter.with_clip_rect(visible).galley(origin, galley, ink);
}

/// A render target retains just its visible paint list. Transforms, camera
/// movement, unrelated UI and hidden child edits never invalidate its ink.
#[derive(Default)]
pub(crate) struct SurfaceLayer {
    rows: Vec<(ScreenPanel, Frame)>,
    scale: f32,
}
impl SurfaceLayer {
    pub fn refresh(&mut self, world: &World, index: u32, viewport: Rect, scale: f32) -> bool {
        let mut len = 0;
        let mut dirty = self.scale != scale;
        self.scale = scale;
        let root = Frame {
            rect: viewport,
            clip: viewport,
        };
        walk(world, vec![(index, root)], scale, |_, panel, frame, _| {
            match self.rows.get_mut(len) {
                Some((last, was)) if last == panel && *was == frame => (),
                Some((last, was)) => {
                    last.clone_from(panel);
                    *was = frame;
                    dirty = true;
                }
                None => {
                    self.rows.push((panel.clone(), frame));
                    dirty = true;
                }
            }
            len += 1;
        });
        dirty |= len != self.rows.len();
        self.rows.truncate(len);
        dirty
    }
    pub fn draw(&self, painter: &Painter) {
        let families = painter.ctx().fonts(|fonts| fonts.families());
        for (panel, frame) in &self.rows {
            paint_panel(painter, &families, panel, *frame, self.scale);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ecs::{COMPONENT_SCREEN_PANEL, EntityId, entity_snapshot};
    use serde_json::json;

    fn add(world: &mut World, value: serde_json::Value) -> EntityId {
        let id = world.create_entity();
        assert!(world.set_component(&id, COMPONENT_SCREEN_PANEL, value));
        id
    }

    #[test]
    fn surface_is_an_independent_clipped_layer_with_retained_paint() {
        let mut world = World::new();
        let hud = add(&mut world, json!({"order":2}));
        let page = add(
            &mut world,
            json!({"surfaceScale":2,"size":[240,120],"offset":[2000,0]}),
        );
        let child = add(
            &mut world,
            json!({"anchor":[1,1],"offset":[10,0],"size":[96,30],"text":"Chapter I"}),
        );
        let back = add(&mut world, json!({"surfaceScale":1,"size":[100,48]}));
        assert!(world.set_parent(page, Some(hud)));
        assert!(world.set_parent(child, Some(page)));
        assert!(world.set_parent(back, Some(page)));
        let v = Rect::from_min_size(pos2(0., 0.), vec2(480., 240.));
        let mut screen = Vec::new();
        visit(&world, v, v, |idx, _, _, _| screen.push(idx));
        assert_eq!(screen, [hud.index]);
        let mut layer = SurfaceLayer::default();
        assert!(layer.refresh(&world, page.index, v, 2.));
        assert_eq!(layer.rows.len(), 2);
        assert_eq!(layer.rows[0].1.rect, v);
        assert_eq!(layer.rows[1].1.clip.width(), 172.);
        assert!(!layer.refresh(&world, page.index, v, 2.));
        assert!(world.set_component(&child, COMPONENT_SCREEN_PANEL, json!({"text":"Chapter II"})));
        assert!(layer.refresh(&world, page.index, v, 2.));
        world.set_enabled(&child, false);
        assert!(layer.refresh(&world, page.index, v, 2.));
        assert_eq!(layer.rows.len(), 1);
        assert!(world.destroy_entity(child));
        assert!(!layer.refresh(&world, page.index, v, 2.));
        let snapshot = entity_snapshot(&world, page).expect("live");
        assert_eq!(
            snapshot.components[COMPONENT_SCREEN_PANEL]["surfaceScale"],
            2.
        );
    }

    #[test]
    fn layout_is_local_and_clipped_with_stable_stacking() {
        let mut world = World::new();
        let top = add(&mut world, json!({"order":2}));
        let bottom = add(
            &mut world,
            json!({"anchor":[1,1],"offset":[10,-10],"size":[200,100]}),
        );
        let child = add(&mut world, json!({"anchor":[1,1],"size":[40,20],"order":7}));
        let first = add(&mut world, json!({"order":-1}));
        for id in [child, first] {
            assert!(world.set_parent(id, Some(bottom)));
        }
        let viewport = Rect::from_min_size(pos2(40., 20.), vec2(1280., 360.));
        let mut layout = Vec::new();
        visit(&world, viewport, viewport, |idx, _, frame, _| {
            layout.push((idx, frame))
        });
        let ids: Vec<_> = layout.iter().map(|(i, _)| *i).collect();
        assert_eq!(ids, [bottom.index, first.index, child.index, top.index]);
        assert_eq!(layout[0].1.rect.min, pos2(1225., 325.));
        assert_eq!(layout[2].1.rect.min, pos2(1305., 365.));
        assert_eq!(layout[2].1.clip.width(), 15.);
        world.set_enabled(&bottom, false);
        visit(&world, viewport, viewport, |idx, _, _, _| {
            assert_eq!(idx, top.index)
        });
    }

    #[test]
    fn panel_survives_snapshot_and_clone_and_leaves_no_stale_rows() -> anyhow::Result<()> {
        let mut world = World::new();
        let id = add(
            &mut world,
            json!({"text":"First","fontSize":24,"borderWidth":2,"circle":true,"align":"right"}),
        );
        let copy = world.clone_entity(id, true, None)?;
        assert_eq!(
            world.screen_panels[&copy.index],
            world.screen_panels[&id.index]
        );
        let snapshot = entity_snapshot(&world, copy).expect("live copy");
        let value = &snapshot.components[COMPONENT_SCREEN_PANEL];
        assert_eq!(value["text"], "First");
        assert_eq!(value["borderWidth"], 2.);
        assert_eq!(value["circle"], true);
        assert_eq!(value["align"], "right");
        assert!(world.remove_component(&copy, COMPONENT_SCREEN_PANEL));
        assert!(world.destroy_entity(id));
        assert!(world.screen_panels.is_empty());
        Ok(())
    }

    #[test]
    fn players_resolve_mod_fonts_on_first_frame_at_native_and_scaled_output() {
        use crate::vfs::LayeredVfs;
        let mut world = World::new();
        let path = "test://fonts/buttons.ttf";
        add(
            &mut world,
            json!({"text":"A","font":path,"fontSize":18,"size":[100,40]}),
        );
        let mut vfs = LayeredVfs::new();
        let defs = egui::FontDefinitions::default();
        let face = &defs.families[&egui::FontFamily::Proportional][0];
        vfs.set_modified(path.into(), defs.font_data[face].font.to_vec());
        let view = Rect::from_min_size(pos2(0., 0.), vec2(1280., 720.));
        for scale in [1., 3.] {
            let ctx = egui::Context::default();
            ctx.set_pixels_per_point(scale);
            let panels = ScreenPanels::prepare(&ctx, &world, &vfs);
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(view),
                    ..Default::default()
                },
                |ctx| panels.draw(&ctx.layer_painter(egui::LayerId::background()), view),
            );
            let text = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) => Some(t),
                    _ => None,
                })
                .expect("custom font panel was painted");
            assert_eq!(output.pixels_per_point, scale);
            assert_eq!(
                text.galley.job.sections[0].format.font_id.family,
                egui::FontFamily::Name(path.into())
            );
        }
    }

    #[test]
    fn rounded_gradients_and_paths_share_the_panel_clip() {
        let mut world = World::new();
        add(
            &mut world,
            json!({
                "cornerRadius":99,"offset":[12,30],"size":[48,32],
                "background":[0,0,0,1],"backgroundEnd":[1,1,1,1],
                "paths":[[[0,0.5],[0.5,1],[1,0]]],"strokeWidth":2
            }),
        );
        let ctx = egui::Context::default();
        let view = Rect::from_min_size(pos2(0., 0.), vec2(1280., 720.));
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(view),
                ..Default::default()
            },
            |ctx| {
                draw_screen_panels(
                    &ctx.layer_painter(egui::LayerId::background()),
                    view,
                    &world,
                );
            },
        );
        assert!(out.shapes.iter().any(
            |s| matches!(&s.shape,egui::Shape::Mesh(m) if m.vertices.len()>4 && m.is_valid())
        ));
        assert!(
            out.shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Path(p)
            if p.points==[pos2(12.,46.),pos2(36.,62.),pos2(60.,30.)] && p.stroke.width==2.))
        );
    }

    #[test]
    fn headless_paint_produces_rectangles_and_text_inside_the_view() {
        let mut world = World::new();
        add(
            &mut world,
            json!({
                "text":"Two words\nsecond","fontSize":14,"align":"center",
                "background":[0,0,0,1],"borderWidth":1,"size":[180,80],"offset":[-12,6]
            }),
        );
        let ctx = egui::Context::default();
        let view = Rect::from_min_size(pos2(0., 0.), vec2(1280., 720.));
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(view),
                ..Default::default()
            },
            |ctx| {
                draw_screen_panels(
                    &ctx.layer_painter(egui::LayerId::background()),
                    view,
                    &world,
                );
            },
        );
        assert!(output.shapes.len() >= 3);
        assert!(
            output
                .shapes
                .iter()
                .all(|s| view.contains_rect(s.clip_rect))
        );
        let text = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t),
                _ => None,
            })
            .expect("text was painted");
        assert!(((text.pos + text.galley.rect.center().to_vec2()).x - 78.).abs() < 1.);
    }
}
