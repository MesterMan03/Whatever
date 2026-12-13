//! Mod-owned screen space. Painting never reserves input or alters a camera.
use crate::ecs::{ScreenPanel, TextAlign, World};
use egui::{Color32, FontId, Painter, Rect, Rgba, Stroke, StrokeKind, pos2, vec2};

#[derive(Clone, Copy)]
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
    let mut stack: Vec<_> = world
        .screen_panels
        .keys()
        .filter_map(|&idx| {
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
    let key = |&(idx, _): &(u32, Frame)| std::cmp::Reverse((world.screen_panels[&idx].order, idx));
    stack.sort_unstable_by_key(key);
    while let Some((idx, parent)) = stack.pop() {
        let panel = &world.screen_panels[&idx];
        let Some(frame) = parent.child(panel, scale) else {
            continue;
        };
        paint(idx, panel, frame, scale);
        if let Some(children) = world.children.get(&idx) {
            let from = stack.len();
            stack.extend(children.iter().filter_map(|&i| {
                (world.screen_panels.contains_key(&i) && !world.disabled.contains(&i))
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

/// Render at 720 virtual units per viewport height, after camera effects
/// and before the host's developer overlays. Coordinates increase right/down.
pub fn draw_screen_panels(painter: &Painter, viewport: Rect, world: &World) {
    visit(
        world,
        viewport,
        painter.clip_rect(),
        |_, panel, frame, scale| {
            let painter = painter.with_clip_rect(frame.clip);
            let rect = frame.rect;
            if panel.background[3] > 0. {
                painter.rect_filled(rect, 0., color(panel.background));
            }
            let half = rect.width().min(rect.height()) * 0.5;
            let border = (panel.border_width * scale).clamp(0., half);
            if border > 0. && panel.border[3] > 0. {
                painter.rect_stroke(
                    rect,
                    0.,
                    Stroke::new(border, color(panel.border)),
                    StrokeKind::Inside,
                );
            }
            let inner = rect.shrink(border + (panel.padding * scale).max(0.));
            let visible = inner.intersect(frame.clip);
            if panel.text.is_empty() || panel.color[3] <= 0. || !visible.is_positive() {
                return;
            }
            let font_size = (panel.font_size * scale).clamp(1., 160.);
            let font = if panel.monospace {
                FontId::monospace(font_size)
            } else {
                FontId::proportional(font_size)
            };
            let ink = color(panel.color);
            let text: String = panel.text.chars().take(8192).collect();
            let mut job = egui::text::LayoutJob::simple(text, font, ink, inner.width());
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
        },
    );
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
            json!({"text":"First","fontSize":24,"borderWidth":2,"align":"right"}),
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
        assert_eq!(value["align"], "right");
        assert!(world.remove_component(&copy, COMPONENT_SCREEN_PANEL));
        assert!(world.destroy_entity(id));
        assert!(world.screen_panels.is_empty());
        Ok(())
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
