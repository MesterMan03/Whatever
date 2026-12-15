use super::{Mode, Page, Profiler};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape, vec2};
use whatever_engine::profiler::Track;
use whatever_engine::runtime::FrameTimings;
use winit::keyboard::ModifiersState;

fn inspector() -> Profiler {
    let mut p = Profiler::new("Window test");
    p.save_on_exit = false;
    p.mode = Mode::Closed;
    p.previous = Mode::Closed;
    for n in 1..=8 {
        p.history.frame(
            FrameTimings {
                frame_number: n,
                frame_ms: 15.,
                cpu_ms: 6.,
                render_width: 1280,
                render_height: 720,
                width: 1280,
                height: 720,
                ..Default::default()
            },
            n,
            Track::new(true),
            Default::default(),
        );
    }
    p
}

#[test]
fn shortcuts_keep_play_and_inspection_separate() {
    let mut p = inspector();
    p.modifiers = ModifiersState::CONTROL | ModifiersState::SHIFT;
    p.toggle(false);
    assert!(p.mode == Mode::Separate && p.recording() && !p.interactive());
    p.toggle(false);
    assert!(p.interactive());
    p.toggle(true);
    assert!(p.mode == Mode::Closed);
    p.modifiers = ModifiersState::SHIFT;
    p.toggle(false);
    assert!(p.mode == Mode::Hud && !p.interactive());
    p.modifiers = Default::default();
    p.toggle(false);
    assert!(p.mode == Mode::Full);
    p.move_inspector();
    p.toggle(false);
    assert!(p.mode == Mode::Closed);
    p.modifiers = ModifiersState::CONTROL | ModifiersState::SHIFT;
    p.toggle(false);
    p.window_failed(anyhow::anyhow!("no compatible surface"));
    assert!(p.interactive() && p.recording());
}

fn run(p: &mut Profiler, ctx: &Context, size: [f32; 2], events: Vec<Event>) -> Vec<(String, Pos2)> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(size[0], size[1]))),
        events,
        ..Default::default()
    };
    let frame = ctx.run(input, |ctx| p.display(ctx));
    fn visit(shape: &Shape, out: &mut Vec<(String, Pos2)>) {
        match shape {
            Shape::Text(t) => out.push((
                t.galley.text().to_owned(),
                t.pos + t.galley.rect.center().to_vec2(),
            )),
            Shape::Vec(group) => {
                for s in group {
                    visit(s, out);
                }
            }
            _ => {}
        }
    }
    let mut labels = vec![];
    for s in &frame.shapes {
        visit(&s.shape, &mut labels);
    }
    labels
}

// Exercise actual button layout and input entirely inside egui, without a
// native window, physical cursor movement or a desktop event injection.
fn click(p: &mut Profiler, ctx: &Context, size: [f32; 2], target: &str) {
    run(p, ctx, size, vec![]);
    let labels = run(p, ctx, size, vec![]);
    let pos = labels
        .iter()
        .find(|(s, _)| s == target)
        .unwrap_or_else(|| panic!("missing {target}: {labels:?}"))
        .1;
    assert!(
        pos.x >= 0. && pos.y >= 0. && pos.x < size[0] && pos.y < size[1],
        "{target} at {pos:?}"
    );
    run(p, ctx, size, vec![Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        run(
            p,
            ctx,
            size,
            vec![Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::default(),
            }],
        );
    }
}

#[test]
fn dock_and_detach_preserve_one_paused_capture() {
    let mut p = inspector();
    let game = Context::default();
    let window = Context::default();
    let large = [1280., 720.];
    let compact = [640., 440.];
    p.toggle(false);
    click(&mut p, &game, large, "Pause");
    assert!(p.paused && p.choice == Some(8));
    click(&mut p, &game, large, "Scene");
    assert!(p.page == Page::Scene);
    p.filter = "case".into();
    click(&mut p, &game, large, "Pop out");
    assert!(p.mode == Mode::Separate && !p.interactive());
    assert!(p.paused && p.page == Page::Scene && p.filter == "case");
    click(&mut p, &window, compact, "Dock");
    assert!(p.interactive() && p.paused && p.choice == Some(8));
    click(&mut p, &game, large, "Resume");
    assert!(p.recording() && p.choice.is_none());
    click(&mut p, &game, large, "Pop out");
    for (name, page) in [
        ("CPU stages", Page::Cpu),
        ("Scripts", Page::Scripts),
        ("Materials", Page::Materials),
        ("Scene", Page::Scene),
        ("Statistics", Page::Summary),
        ("GPU passes", Page::Gpu),
    ] {
        click(&mut p, &window, large, name);
        assert!(p.page == page, "could not select {name}");
    }
    click(&mut p, &window, large, "Clear");
    assert!(p.history.frames.is_empty());
    click(&mut p, &window, large, "Dock");
    assert!(p.interactive());
}
