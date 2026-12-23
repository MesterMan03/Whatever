use super::*;
use engine::{
    ecs::EntityId,
    runtime::{EditorBatch, EditorServer, EntityEdit, ParentEdit, SiblingOrder, ValueEdit},
};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Scene,
    Paused,
}
pub(super) struct LiveSession {
    pub saved: Option<Document>,
    pub link: EditorServer,
    undo: Vec<(EditorBatch, EditorBatch)>,
    redo: Vec<(EditorBatch, EditorBatch)>,
    selection: Option<String>,
    counter: u64,
    pub camera: Option<EntityId>,
    pub render_stale: bool,
    grouping: bool,
    awaiting_creation: Option<u64>,
}
impl LiveSession {
    pub fn new(link: EditorServer, saved: Option<Document>) -> Self {
        Self {
            saved,
            link,
            undo: vec![],
            redo: vec![],
            selection: None,
            counter: 0,
            camera: None,
            render_stale: false,
            grouping: false,
            awaiting_creation: None,
        }
    }
}
fn find_row(items: &[SceneEntity], id: &str, path: &mut Vec<usize>) -> bool {
    for (index, e) in items.iter().enumerate() {
        path.push(index);
        if e.script_id.as_deref() == Some(id) || find_row(&e.children, id, path) {
            return true;
        }
        path.pop();
    }
    false
}
fn paths(scene: &SceneDocument) -> BTreeMap<String, (Vec<usize>, Option<String>)> {
    fn walk(
        items: &[SceneEntity],
        path: &mut Vec<usize>,
        parent: Option<String>,
        out: &mut BTreeMap<String, (Vec<usize>, Option<String>)>,
    ) {
        for (i, e) in items.iter().enumerate() {
            path.push(i);
            if let Some(id) = &e.script_id {
                out.insert(id.clone(), (path.clone(), parent.clone()));
            }
            walk(&e.children, path, e.script_id.clone(), out);
            path.pop();
        }
    }
    let mut out = BTreeMap::new();
    walk(&scene.entities, &mut vec![], None, &mut out);
    out
}
fn value_diff(before: &Value, after: &Value, path: &mut Vec<String>, out: &mut Vec<ValueEdit>) {
    if before == after {
        return;
    }
    match (before, after) {
        (Value::Object(a), Value::Object(b)) => {
            for key in a
                .keys()
                .chain(b.keys())
                .collect::<std::collections::BTreeSet<_>>()
            {
                path.push(key.clone());
                match (a.get(key), b.get(key)) {
                    (Some(a), Some(b)) => value_diff(a, b, path, out),
                    (_, value) => out.push(ValueEdit {
                        path: path.clone(),
                        value: value.cloned(),
                    }),
                };
                path.pop();
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                path.push(i.to_string());
                value_diff(a, b, path, out);
                path.pop();
            }
        }
        _ => out.push(ValueEdit {
            path: path.clone(),
            value: Some(after.clone()),
        }),
    }
}
fn difference(before: &SceneDocument, after: &SceneDocument) -> EditorBatch {
    let a = paths(before);
    let b = paths(after);
    let mut result = EditorBatch::default();
    for (id, (path, parent)) in &b {
        let Some(node) = entity_at(&after.entities, path) else {
            continue;
        };
        let Some((previous, old_parent)) = a.get(id) else {
            if parent.as_ref().is_none_or(|p| a.contains_key(p)) {
                result.create.push((parent.clone(), node.clone()));
            }
            continue;
        };
        let Some(old) = entity_at(&before.entities, previous) else {
            continue;
        };
        if parent != old_parent {
            result.parents.push(ParentEdit {
                id: id.clone(),
                parent: parent.clone(),
            });
        }
        let mut components = BTreeMap::new();
        for kind in old
            .components
            .keys()
            .chain(node.components.keys())
            .collect::<std::collections::BTreeSet<_>>()
        {
            if engine::runtime::read_only(kind) {
                continue;
            }
            let mut edits = vec![];
            match (old.components.get(kind), node.components.get(kind)) {
                (Some(old), Some(new)) => value_diff(old, new, &mut vec![], &mut edits),
                (_, value) => edits.push(ValueEdit {
                    path: vec![],
                    value: value.cloned(),
                }),
            };
            if !edits.is_empty() {
                components.insert(kind.clone(), edits);
            }
        }
        let edit = EntityEdit {
            id: id.clone(),
            name: (old.name != node.name).then(|| node.name.clone()),
            enabled: (old.enabled != node.enabled).then_some(node.enabled),
            tags: (old.tags != node.tags).then(|| node.tags.clone()),
            components,
        };
        if edit.name.is_some()
            || edit.enabled.is_some()
            || edit.tags.is_some()
            || !edit.components.is_empty()
        {
            result.edits.push(edit);
        }
    }
    for (id, (_, parent)) in &a {
        if !b.contains_key(id) && parent.as_ref().is_none_or(|p| b.contains_key(p)) {
            result.destroy.push(id.clone());
        }
    }
    fn orders(
        items: &[SceneEntity],
        parent: Option<String>,
        out: &mut BTreeMap<Option<String>, Vec<String>>,
    ) {
        out.insert(
            parent,
            items.iter().filter_map(|e| e.script_id.clone()).collect(),
        );
        for e in items {
            orders(&e.children, e.script_id.clone(), out);
        }
    }
    let mut old = BTreeMap::new();
    let mut new = BTreeMap::new();
    orders(&before.entities, None, &mut old);
    orders(&after.entities, None, &mut new);
    for (parent, children) in new {
        if old.get(&parent) != Some(&children) {
            result.orders.push(SiblingOrder { parent, children });
        }
    }
    result
}
fn rebase(batch: &mut EditorBatch, mapping: &HashMap<String, String>) {
    fn id(value: &mut String, map: &HashMap<String, String>) {
        if let Some(next) = map.get(value) {
            *value = next.clone();
        }
    }
    fn refs(value: &mut Value, map: &HashMap<String, String>) {
        match value {
            Value::Object(o) => {
                if let Some(Value::String(value)) = o.get_mut("$entity") {
                    id(value, map);
                } else {
                    for value in o.values_mut() {
                        refs(value, map);
                    }
                }
            }
            Value::Array(a) => {
                for value in a {
                    refs(value, map)
                }
            }
            _ => {}
        }
    }
    fn node(e: &mut SceneEntity, map: &HashMap<String, String>) {
        if let Some(value) = &mut e.script_id {
            id(value, map);
        }
        for v in e.components.values_mut() {
            refs(v, map);
        }
        for e in &mut e.children {
            node(e, map);
        }
    }
    for edit in &mut batch.edits {
        id(&mut edit.id, mapping);
        for edits in edit.components.values_mut() {
            for edit in edits {
                if let Some(value) = &mut edit.value {
                    refs(value, mapping);
                }
            }
        }
    }
    for p in &mut batch.parents {
        id(&mut p.id, mapping);
        if let Some(p) = &mut p.parent {
            id(p, mapping);
        }
    }
    for order in &mut batch.orders {
        if let Some(parent) = &mut order.parent {
            id(parent, mapping);
        }
        for child in &mut order.children {
            id(child, mapping);
        }
    }
    for i in &mut batch.destroy {
        id(i, mapping);
    }
    for (parent, e) in &mut batch.create {
        if let Some(parent) = parent {
            id(parent, mapping);
        }
        node(e, mapping);
    }
}
fn merge_edits(target: &mut EditorBatch, source: &EditorBatch, replace: bool) {
    for edit in &source.edits {
        if let Some(old) = target.edits.iter_mut().find(|e| e.id == edit.id) {
            if (replace || old.name.is_none())
                && let Some(name) = &edit.name
            {
                old.name = Some(name.clone());
            }
            if (replace || old.enabled.is_none())
                && let Some(enabled) = edit.enabled
            {
                old.enabled = Some(enabled);
            }
            for (kind, changes) in &edit.components {
                let current = old.components.entry(kind.clone()).or_default();
                for change in changes {
                    if let Some(existing) = current.iter_mut().find(|e| e.path == change.path) {
                        if replace {
                            *existing = change.clone();
                        }
                    } else {
                        current.push(change.clone());
                    }
                }
            }
        } else {
            target.edits.push(edit.clone());
        }
    }
}
impl Editor {
    pub(super) fn poll_live(&mut self) {
        let Some(session) = &mut self.live else {
            return;
        };
        let (snapshot, replies, error) = session.link.take();
        if let Some(error) = error {
            self.status = error;
        }
        for reply in replies {
            if reply.error.is_some() && session.awaiting_creation == Some(reply.sequence) {
                session.awaiting_creation = None;
            }
            if let Some(error) = reply.error {
                self.status = format!("Live edit rejected: {error}");
                self.inspector_error = Some(error);
            }
            if !reply.created.is_empty() {
                if let Some(doc) = &mut self.document {
                    let mut wrapper = EditorBatch::default();
                    wrapper.create.push((
                        None,
                        SceneEntity {
                            children: std::mem::take(&mut doc.scene.entities),
                            ..Default::default()
                        },
                    ));
                    rebase(&mut wrapper, &reply.created);
                    doc.scene.entities = wrapper.create.remove(0).1.children;
                }
                if let Some(entity) = &mut self.inspector_entity {
                    let mut wrapper = EditorBatch::default();
                    wrapper.create.push((None, entity.clone()));
                    rebase(&mut wrapper, &reply.created);
                    *entity = wrapper.create.remove(0).1;
                }

                for pair in session.undo.iter_mut().chain(session.redo.iter_mut()) {
                    rebase(&mut pair.0, &reply.created);
                    rebase(&mut pair.1, &reply.created);
                }
                if let Some(id) = session
                    .selection
                    .as_ref()
                    .and_then(|id| reply.created.get(id))
                {
                    session.selection = Some(id.clone());
                }
            }
        }
        let inspecting = self.has_dialog();
        if let Some(session) = &self.live {
            session.link.inspect(inspecting);
        }
        let Some(snapshot) = snapshot else {
            return;
        };
        self.apply_frame(snapshot);
    }
    fn apply_frame(&mut self, snapshot: engine::runtime::EditorFrame) {
        if let Some(session) = &mut self.live {
            session.camera = snapshot.camera;
        }
        let world = snapshot.world;
        if self
            .live
            .as_ref()
            .and_then(|s| s.awaiting_creation)
            .is_some_and(|sequence| snapshot.sequence < sequence)
        {
            self.live_world(world, snapshot.render_changes);
            self.preview_dirty = false;
            return;
        }
        if let Some(session) = &mut self.live {
            session.awaiting_creation = None;
        }
        let selected = self
            .document
            .as_ref()
            .and_then(|d| entity_at(&d.scene.entities, &d.selected))
            .and_then(|e| e.script_id.clone());
        if let Some(id) = selected
            && let Some(session) = &mut self.live
        {
            session.selection = Some(id);
        }
        let mut scene = snapshot.scene;
        let mut selection = self
            .document
            .as_ref()
            .map(|d| d.selected.clone())
            .unwrap_or_default();
        if let Some(id) = self.live.as_ref().and_then(|s| s.selection.as_deref())
            && entity_at(&scene.entities, &selection).and_then(|e| e.script_id.as_deref())
                != Some(id)
        {
            selection.clear();
            find_row(&scene.entities, id, &mut selection);
        }
        let holding =
            self.ctx.wants_keyboard_input() || self.gizmo_drag.is_some() || self.inspector_dirty;
        if holding
            && let Some(held) = &mut self.inspector_entity
            && let Some(current) = entity_mut(&mut scene.entities, &selection)
        {
            let children = std::mem::take(&mut current.children);
            *current = crate::document::inspector_row(held);
            current.children = children;
        }
        let mut old = SceneDocument::default();
        if let Some(doc) = &mut self.document {
            old = std::mem::replace(&mut doc.scene, scene);
            doc.selected = selection;
            doc.dirty = false;
        }
        if !holding {
            self.sync_selection();
        }
        let previous = self.live_world(world, snapshot.render_changes);
        if let Some(session) = &self.live {
            session.link.retire(previous, old);
        }
        self.preview_dirty = false;
    }
    fn live_world(
        &mut self,
        world: World,
        changes: Option<Vec<engine::script::RenderCommand>>,
    ) -> World {
        let previous = std::mem::replace(&mut self.world, world);
        if self.view == View::Paused {
            if let Some(session) = &mut self.live {
                session.render_stale = true;
            }
        } else if self.live.as_ref().is_some_and(|s| s.render_stale) {
            self.sync_live_renderer();
        } else if let Some(renderer) = &mut self.renderer {
            for cmd in changes
                .unwrap_or_else(|| engine::script::RenderCommand::between(&previous, &self.world))
            {
                engine::renderer::apply_render_command(&cmd, renderer, &self.world, &self.vfs);
            }
        }
        previous
    }
    pub(super) fn sync_live_renderer(&mut self) {
        let Some(session) = &mut self.live else {
            return;
        };
        if !session.render_stale {
            return;
        }
        session.render_stale = false;
        if let Some(renderer) = &mut self.renderer {
            renderer.scene = engine::renderer::Scene::new();
            renderer.text = engine::renderer::GlyphonText::new();
            for command in engine::script::RenderCommand::upsert_hierarchy(
                &self.world,
                self.world.allocator.alive_entity_ids(),
            ) {
                engine::renderer::apply_render_command(&command, renderer, &self.world, &self.vfs);
            }
        }
    }
    pub(super) fn live_changes(&mut self) -> anyhow::Result<()> {
        let Some(session) = &mut self.live else {
            return Ok(());
        };
        if session.awaiting_creation.is_some() {
            return Ok(());
        }
        let Some(doc) = &mut self.document else {
            return Ok(());
        };
        fn ids(items: &mut [SceneEntity], counter: &mut u64) {
            for e in items {
                if e.script_id.is_none() {
                    *counter += 1;
                    e.script_id = Some(format!("editor_new_{counter}"));
                }
                ids(&mut e.children, counter);
            }
        }
        let dragging = self.gizmo_drag.is_some() || self.ctx.input(|i| i.pointer.primary_down());
        let Some(change) = doc.live_before.take() else {
            session.grouping &= dragging;
            return Ok(());
        };
        use crate::document::{LiveBefore, inspector_row};
        let pair = |before: &SceneDocument, after: &SceneDocument| {
            (difference(before, after), difference(after, before))
        };
        let (batch, inverse) = match change {
            LiveBefore::Tree(before) => {
                ids(&mut doc.scene.entities, &mut session.counter);
                pair(&before, &doc.scene)
            }
            LiveBefore::Row(path, before) => {
                let current = entity_at(&doc.scene.entities, &path).context("edited row")?;
                let single = |row| SceneDocument {
                    version: 1,
                    entities: vec![row],
                };
                pair(&single(before), &single(inspector_row(current)))
            }
        };
        doc.dirty = false;
        self.preview_dirty = false;
        if batch.is_empty() {
            session.grouping &= dragging;
            return Ok(());
        }
        session.selection =
            entity_at(&doc.scene.entities, &doc.selected).and_then(|e| e.script_id.clone());
        let sequence = session.link.edit(batch.clone())?;
        if !batch.create.is_empty() {
            session.awaiting_creation = Some(sequence);
        }
        if session.grouping
            && batch.parents.is_empty()
            && batch.orders.is_empty()
            && batch.create.is_empty()
            && batch.destroy.is_empty()
            && let Some((forward, backward)) = session.undo.last_mut()
        {
            merge_edits(forward, &batch, true);
            merge_edits(backward, &inverse, false);
        } else {
            session.undo.push((batch, inverse));
        }
        session.grouping = dragging;
        if session.undo.len() > 100 {
            session.undo.remove(0);
        }
        session.redo.clear();
        doc.dirty = false;
        self.preview_dirty = false;
        Ok(())
    }
    pub(super) fn live_waiting(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|s| s.awaiting_creation.is_some())
    }
    pub(super) fn live_undo(&mut self, redo: bool) -> anyhow::Result<()> {
        let session = self.live.as_mut().context("Play session")?;
        let source = if redo {
            &mut session.redo
        } else {
            &mut session.undo
        };
        if let Some(pair) = source.pop() {
            session
                .link
                .edit(if redo { pair.0.clone() } else { pair.1.clone() })?;
            if redo {
                session.undo.push(pair);
            } else {
                session.redo.push(pair);
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn live_row_changes_keep_children_and_do_not_snapshot_the_whole_tree() -> anyhow::Result<()> {
        let mut editor = Editor::new(None, None);
        editor.live = Some(LiveSession::new(EditorServer::listen()?, None));
        let scene = SceneDocument {
            version: 1,
            entities: vec![SceneEntity {
                script_id: Some("1:1".into()),
                name: "Root".into(),
                children: vec![SceneEntity {
                    script_id: Some("2:1".into()),
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        editor.document = Some(Document::live(scene));
        editor.select(vec![0])?;
        let row = editor.inspector_entity.as_mut().context("selection")?;
        assert!(row.children.is_empty());
        row.name = "Edited".into();
        editor.inspector_dirty = true;
        editor.commit_inspector()?;
        let doc = editor.document.as_ref().context("live")?;
        assert_eq!(doc.scene.entities[0].children.len(), 1);
        assert!(matches!(
            doc.live_before,
            Some(crate::document::LiveBefore::Row(_, _))
        ));
        editor.live_changes()?;
        let session = editor.live.as_ref().context("session")?;
        assert_eq!(session.undo.len(), 1);
        let (forward, back) = &session.undo[0];
        assert_eq!(forward.edits[0].name.as_deref(), Some("Edited"));
        assert_eq!(back.edits[0].name.as_deref(), Some("Root"));
        assert!(forward.destroy.is_empty() && back.create.is_empty());
        Ok(())
    }

    /// Measures Studio CPU work, including UI layout, render diff and tessellation.
    /// No monitor, graphics device, game or network throughput is assumed.
    #[test]
    #[ignore = "manual performance probe"]
    fn live_frame_times() -> anyhow::Result<()> {
        let mut editor = Editor::new(None, None);
        editor.theme();
        editor.project = Some(Project {
            schema_version: 2,
            game: engine::mods::GameInfo {
                name: "Frame test".into(),
                id: "probe".into(),
                ..Default::default()
            },
            mods: vec![],
            build: Default::default(),
            platform: Default::default(),
            path: "frame-test/whatever.wproject".into(),
        });
        editor.live = Some(LiveSession::new(EditorServer::listen()?, None));
        editor.document = Some(Document::live(SceneDocument::default()));
        editor.view = View::Scene;
        let mut world = World::new();
        for n in 0..2000 {
            let id = world.create_entity();
            world.names.insert(id.index, format!("Sprite {n}"));
            world.transforms.insert(id.index, Default::default());
            world.set_component(
                &id,
                "core:sprite_renderer",
                json!({"texture":"core://a.png","shader":"core://a.wgsl"}),
            );
        }
        let ctx = editor.ctx.clone();
        let mut times = Vec::new();
        for n in 0..130 {
            for index in 0..100 {
                world
                    .transforms
                    .get_mut(&index)
                    .context("transform")?
                    .position[0] = n as f32;
            }
            let frame = engine::runtime::EditorFrame {
                render_changes: None,
                world: world.clone(),
                scene: engine::runtime::editor_scene(&world),
                camera: None,
                sequence: n,
            };
            let t = std::time::Instant::now();
            let cmds = engine::script::RenderCommand::between(&editor.world, &frame.world);
            if n > 0 {
                assert_eq!(cmds.len(), 100);
            }
            editor.apply_frame(frame);
            if n == 0 {
                editor.select(vec![2])?;
            }
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1440., 900.),
                    )),
                    events: vec![egui::Event::PointerMoved(egui::pos2(350. + n as f32, 160.))],
                    ..Default::default()
                },
                |ctx| editor.ui(ctx),
            );
            editor.live_changes()?;
            std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
            if n >= 10 {
                times.push(t.elapsed().as_micros());
            }
        }
        times.sort();
        use std::io::Write;
        writeln!(
            std::io::stderr(),
            "Studio CPU 2000 sprites, 100 moving, 120 frames, us: median {} p95 {} max {}",
            times[60],
            times[114],
            times[119]
        )?;
        Ok(())
    }
    #[cfg(all(windows, feature = "native-play-probe"))]
    #[test]
    #[ignore = "requires a disposable game, a desktop player and a graphics device"]
    fn native_play_frame_times() -> anyhow::Result<()> {
        use std::{io::Write, time::Instant};
        use winit::platform::windows::EventLoopBuilderExtWindows;
        ensure!(
            std::env::var_os("WHATEVER_BACKGROUND_TEST").is_some(),
            "set WHATEVER_BACKGROUND_TEST"
        );
        let project = Project::open(Path::new(
            &std::env::var_os("WHATEVER_FRAME_PROJECT").context("test project")?,
        ))?;
        let player = PathBuf::from(std::env::var_os("WHATEVER_TEST_PLAYER").context("player")?);
        let mut editor = Editor::new(None, None);
        editor.set_project(project)?;
        editor.launch_player(&player, ScriptVm::Wasm)?;
        struct Probe {
            editor: Editor,
            times: Vec<Instant>,
            start: Instant,
            edited: bool,
        }
        impl ApplicationHandler for Probe {
            fn resumed(&mut self, el: &ActiveEventLoop) {
                self.editor.resumed(el)
            }
            fn about_to_wait(&mut self, el: &ActiveEventLoop) {
                self.editor.about_to_wait(el);
            }
            fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
                let frame = matches!(event, WindowEvent::RedrawRequested);
                self.editor.window_event(el, id, event);
                if self.editor.player.is_none() || self.start.elapsed().as_secs() > 45 {
                    el.exit();
                    return;
                }
                if frame
                    && self.editor.live.is_some()
                    && self
                        .editor
                        .document
                        .as_ref()
                        .is_some_and(|d| !d.scene.entities.is_empty())
                {
                    if self.times.is_empty() {
                        self.editor.select(vec![0]).expect("select");
                    }
                    if self.times.len() == 120 {
                        let entity = self.editor.inspector_entity.as_mut().expect("selected row");
                        entity.name = "Studio frame probe".into();
                        self.editor.inspector_dirty = true;
                        self.editor.commit_inspector().expect("edit");
                    }
                    if self.times.len() > 120
                        && self
                            .editor
                            .world
                            .names
                            .values()
                            .any(|name| name == "Studio frame probe")
                    {
                        self.edited = true;
                    }
                    self.times.push(Instant::now());
                    if self.times.len() >= 361 {
                        el.exit();
                    }
                }
            }
        }
        let mut probe = Probe {
            editor,
            times: Vec::new(),
            start: Instant::now(),
            edited: false,
        };
        EventLoop::builder()
            .with_any_thread(true)
            .build()?
            .run_app(&mut probe)?;
        ensure!(
            probe.times.len() >= 361,
            "Player failed to deliver frames: {:?}, {} {:?}",
            probe.editor.fatal,
            probe.editor.status,
            probe.editor.logs.iter().rev().take(6).collect::<Vec<_>>()
        );
        let times = &probe.times[60..];
        let mut intervals = times
            .windows(2)
            .map(|p| (p[1] - p[0]).as_micros())
            .collect::<Vec<_>>();
        intervals.sort();
        let fps = 300. / (times[300] - times[0]).as_secs_f64();
        writeln!(
            std::io::stderr(),
            "Studio native 300 frames: {fps:.2} fps, us median {} p95 {} max {}, live entities {}, edit confirmed {}",
            intervals[150],
            intervals[285],
            intervals[299],
            probe.editor.world.allocator.len(),
            probe.edited
        )?;
        ensure!(
            probe.edited,
            "Player failed to acknowledge the inspector edit"
        );
        Ok(())
    }

    #[test]
    fn runtime_diffs_only_change_edited_leaves_and_keep_stable_targets() {
        let before = SceneDocument {
            version: 1,
            entities: vec![SceneEntity {
                script_id: Some("5:2".into()),
                components: BTreeMap::from([(
                    "core:transform".into(),
                    json!({"position":[1,2,3]}),
                )]),
                ..Default::default()
            }],
        };
        let mut after = before.clone();
        after.entities[0]
            .components
            .get_mut("core:transform")
            .expect("transform")["position"][1] = json!(9);
        let edits = difference(&before, &after);
        assert_eq!(edits.edits[0].id, "5:2");
        let change = &edits.edits[0].components["core:transform"];
        assert_eq!(change.len(), 1);
        assert_eq!(change[0].path, ["position", "1"]);
        assert!(difference(&before, &before).is_empty());
    }
    #[test]
    fn paused_viewport_defers_renderer_updates_and_scene_view_consumes_the_latest_world() {
        let mut editor = Editor::new(None, None);
        editor.live = Some(LiveSession::new(
            EditorServer::listen().expect("listen"),
            None,
        ));
        editor.view = View::Paused;
        let mut world = World::new();
        let id = world.create_entity();
        world.set_component(
            &id,
            "core:transform",
            json!({"position":[1,2,3],"rotation":[0,0,0,1],"scale":[1,1,1]}),
        );
        editor.live_world(world.clone(), None);
        assert!(editor.live.as_ref().expect("session").render_stale);
        assert_eq!(editor.world.transforms[&id.index].position, [1.0, 2.0, 3.0]);
        world
            .transforms
            .get_mut(&id.index)
            .expect("transform")
            .position[0] = 9.0;
        editor.live_world(world.clone(), None);
        editor.view = View::Scene;
        editor.live_world(world, None);
        assert!(!editor.live.as_ref().expect("session").render_stale);
        assert_eq!(editor.world.transforms[&id.index].position[0], 9.0);
    }
    #[test]
    fn stop_restores_the_authored_document_and_live_edits_cannot_be_saved() {
        let path = std::env::temp_dir().join(format!(
            "whatever-live-save-{}-{}.wscene",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("time")
                .as_nanos()
        ));
        let source = r#"{"version":1,"entities":[{"script_id":"authored","name":"Original"}]}"#;
        std::fs::write(&path, source).expect("fixture");
        let authored = Document::open(&path).expect("open");
        let mut editor = Editor::new(None, None);
        editor.live = Some(LiveSession::new(
            EditorServer::listen().expect("listen"),
            Some(authored),
        ));
        editor.document = Some(Document::live(SceneDocument {
            version: 1,
            entities: vec![SceneEntity {
                name: "Runtime edit".into(),
                ..Default::default()
            }],
        }));
        editor.document.as_mut().expect("doc").dirty = true;
        assert!(!editor.unsaved());
        assert!(editor.save_scene().is_err());
        assert!(editor.document.as_mut().expect("doc").save().is_err());
        assert_eq!(std::fs::read_to_string(&path).expect("source"), source);
        editor.stop();
        assert_eq!(
            editor.document.as_ref().expect("restored").scene.entities[0].name,
            "Original"
        );
        assert!(!editor.document.as_ref().expect("doc").transient);
        std::fs::remove_file(path).expect("cleanup");
    }
}
