use super::{
    SEND_TIMEOUT, Update, ViewerId, capture,
    catalog::{self, Editor, LiveCatalog, MAX_EDITORS},
    interaction::{Command, Input, Operation},
    viewers::{Subscriptions, Viewer, Viewers},
    warm::{self, WarmEditor},
    windows_host::{self, WindowsHost},
};
use crate::engine::{Engine, wire::Status};
use axum::extract::ws::Message;
use std::{collections::{HashMap, HashSet}, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{MissedTickBehavior, interval, timeout},
};

pub(super) const COMMAND_QUEUE: usize = 64;
const UPDATE_QUEUE: usize = 1;
const MAX_CAPTURE_TASKS: usize = MAX_EDITORS * 2;
const RACK_POLL_INTERVAL: Duration = Duration::from_millis(500);

pub(super) enum Event {
    Join(ViewerId, Viewer),
    Command(ViewerId, Command),
    Leave(ViewerId),
}

struct Window {
    entry: Arc<Editor>,
    shared: Option<Editor>,
    linux: Option<WarmEditor>,
    linux_wanted: bool,
    opening: bool,
    visible: bool,
    generation: u64,
    subscriptions: Subscriptions,
    capture: Option<Arc<capture::Control>>,
    input: Option<Input>,
}

impl Window {
    fn new(entry: Editor) -> Self {
        Self {
            entry: Arc::new(entry),
            shared: None,
            linux: None,
            linux_wanted: false,
            opening: false,
            visible: false,
            generation: 0,
            subscriptions: Subscriptions::default(),
            capture: None,
            input: None,
        }
    }

    fn display_editor<'a>(&'a self, warm: &'a Option<WarmEditor>) -> &'a Editor {
        if let Some(editor) = &self.linux {
            &editor.editor
        } else if let Some(editor) = &self.shared {
            editor
        } else {
            warm.as_ref()
                .filter(|window| self.entry.bundle.is_some() && window.editor.id == self.entry.id)
                .map_or(&self.entry, |window| &window.editor)
        }
    }

    async fn stop(&mut self, warm: &Option<WarmEditor>) {
        if let Some(control) = self.capture.take() {
            control.stop();
        }
        if let Some(input) = self.input.take() {
            input.stop().await;
        }
        let _ = self.display_editor(warm).set_visible(false);
        self.visible = false;
        self.shared.take();
    }

    fn capture_matches(&self, generation: u64) -> bool {
        self.capture.is_some() && self.generation == generation
    }
}

struct Session {
    engine: Engine,
    windows_backend: crate::settings::WindowsBackend,
    windows_by_class: Arc<HashMap<String, usize>>,
    viewers: Viewers,
    windows: HashMap<u16, Window>,
    updates: mpsc::Sender<Update>,
    captures: JoinSet<()>,
    opening: JoinSet<(u16, std::io::Result<Editor>)>,
    linux_opening: JoinSet<(u16, std::io::Result<WarmEditor>)>,
}

impl Session {
    async fn command(&mut self, viewer: ViewerId, command: Command, warm: &mut Option<WarmEditor>) {
        let id = command.editor;
        let Some(fps) = self.viewers.fps(viewer) else {
            return;
        };
        let Some(window) = self.windows.get_mut(&id) else {
            return;
        };
        match command.operation {
            Operation::Subscribe { active: true } => {
                if !window.subscriptions.add(viewer, fps) {
                    return;
                }
                if let Some(control) = &window.capture {
                    control.set_rate(window.subscriptions.capture_rate());
                    control.request_baseline();
                } else if !window.opening
                    && let Err(error) = self.start(id, warm).await
                {
                    eprintln!("VST3 editor preview {id}: {error}");
                    self.close(id, warm).await;
                }
                let controller = self.windows[&id].subscriptions.controller();
                if controller.is_some() {
                    self.viewers
                        .send_control(viewer, id, controller == Some(viewer));
                }
            }
            Operation::Subscribe { active: false } => self.unsubscribe(viewer, id, warm).await,
            operation if window.subscriptions.controller() == Some(viewer) => {
                if let Some(input) = &window.input
                    && timeout(SEND_TIMEOUT, input.commands.send(operation))
                        .await
                        .is_err()
                {
                    self.close(id, warm).await;
                }
            }
            _ => {}
        }
    }

    async fn start(
        &mut self,
        id: u16,
        warm: &mut Option<WarmEditor>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let window = &self.windows[&id];
        if window.entry.deferred_linux() {
            if window.linux.is_some() {
                return self.start_capture(id, warm);
            }
            if window.linux_wanted {
                self.open_linux(id);
            }
            return Ok(());
        }
        let legacy = window.entry.bundle.is_some() && !window.entry.shared_windows();
        if legacy
            && self.windows.values().any(|other| {
                other.entry.id != id
                    && other.entry.bundle.is_some()
                    && !other.entry.shared_windows()
                    && !other.entry.deferred_linux()
                    && !other.subscriptions.is_empty()
            })
        {
            return Err("Another Windows editor is in use on the dedicated display".into());
        }
        let window = self.windows.get_mut(&id).unwrap();
        if window.entry.shared_windows() {
            window
                .subscriptions
                .send_to_all(&mut self.viewers, starting(id));
            window.opening = true;
            let entry = window.entry.clone();
            let engine = self.engine.clone();
            let windows_by_class = self.windows_by_class.clone();
            let backend = self.windows_backend;
            self.opening.spawn(async move {
                let status = engine.status().await;
                let limit = editor_cache_limit(status.as_ref(), &windows_by_class);
                let mut host = windows_host::HOST.lock().await;
                (id, WindowsHost::open(&mut host, &entry, limit, backend).await)
            });
            return Ok(());
        } else if legacy {
            if !warm
                .as_mut()
                .is_some_and(|previous| previous.matches(&window.entry))
            {
                window
                    .subscriptions
                    .send_to_all(&mut self.viewers, starting(id));
            }
            WarmEditor::select(warm, &window.entry, self.windows_backend)
                .await?
                .place_on_shared_display(0)?;
        }
        self.start_capture(id, warm)
    }

    fn open_linux(&mut self, id: u16) {
        let window = self.windows.get_mut(&id).unwrap();
        window.opening = true;
        window.subscriptions.send_to_all(&mut self.viewers, starting(id));
        let entry = window.entry.clone();
        self.linux_opening.spawn(async move { (id, WarmEditor::start(&entry, None).await) });
    }

    async fn reconcile_linux(&mut self, status: &Status, warm: &mut Option<WarmEditor>) {
        let Some(rack) = status.effect_rack.as_ref() else { return };
        let kinds: HashSet<_> = rack.slots.iter().map(|slot| slot.kind).filter(|kind| *kind != 0).collect();
        let mut loaded = HashMap::new();
        for plugin in status.effect_plugins.iter().filter(|plugin| kinds.contains(&plugin.kind)) {
            let count = rack.slots.iter().filter(|slot| slot.kind == plugin.kind).count();
            loaded.insert(plugin.id.to_ascii_uppercase(), count);
        }
        // Catalog order determines the occurrence of each class in the browser.
        for id in 1..=MAX_EDITORS as u16 {
            let Some(window) = self.windows.get_mut(&id).filter(|window| window.entry.deferred_linux()) else {
                continue;
            };
            let remaining = loaded.entry(window.entry.class_id.clone()).or_default();
            let wanted = *remaining != 0;
            *remaining = remaining.saturating_sub(1);
            if window.linux_wanted == wanted { continue; }
            window.linux_wanted = wanted;
            if wanted {
                if !window.opening { self.open_linux(id); }
            } else {
                self.close(id, warm).await;
            }
        }
    }

    async fn linux_ready(
        &mut self,
        id: u16,
        result: std::io::Result<WarmEditor>,
        warm: &mut Option<WarmEditor>,
    ) {
        let window = self.windows.get_mut(&id).unwrap();
        window.opening = false;
        if !window.linux_wanted { return; }
        let result = match result {
            Ok(editor) => match editor.editor.place_on_shared_display(i32::from(id) - 1) {
                Ok(()) => {
                    window.linux = Some(editor);
                    if window.subscriptions.is_empty() { return; }
                    self.start_capture(id, warm)
                }
                Err(error) => Err(error),
            },
            Err(error) => Err(error.into()),
        };
        if let Err(error) = result {
            eprintln!("Linux VST3 editor preview {id}: {error}");
            self.close(id, warm).await;
        }
    }
    fn start_capture(
        &mut self,
        id: u16,
        warm: &Option<WarmEditor>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if self.captures.len() >= MAX_CAPTURE_TASKS {
            return Err("Too many editor captures are stopping".into());
        }
        let window = self.windows.get_mut(&id).unwrap();
        let editor = window.display_editor(warm);
        let (display, drawable) = (editor.display.clone(), editor.window);
        let generation = window.generation + 1;
        let input = Input::connect(editor, generation, &self.updates);
        let visibility = editor.set_visible(true);
        window.input = input;
        visibility?;
        window.visible = true;
        window.generation = generation;
        let control = Arc::new(capture::Control::new(window.subscriptions.capture_rate()));
        window.capture = Some(control.clone());
        let updates = self.updates.clone();
        self.captures.spawn_blocking(move || {
            if let Err(error) = capture::run(&display, drawable, id, generation, &control, &updates)
            {
                eprintln!("VST3 editor preview {id}: {error}");
            }
            if control.is_active() {
                let _ = updates.blocking_send(Update::Closed(id, generation));
            }
        });
        Ok(())
    }

    async fn shared_ready(
        &mut self,
        id: u16,
        result: std::io::Result<Editor>,
        warm: &mut Option<WarmEditor>,
    ) {
        let window = self.windows.get_mut(&id).unwrap();
        window.opening = false;
        if window.subscriptions.is_empty() {
            if let Ok(editor) = result {
                let _ = editor.set_visible(false);
            }
            return;
        }
        let result = match result {
            Ok(editor) => {
                window.shared = Some(editor);
                self.start_capture(id, warm)
            }
            Err(error) => Err(error.into()),
        };
        if let Err(error) = result {
            eprintln!("VST3 editor preview {id}: {error}");
            self.close(id, warm).await;
        }
    }

    async fn unsubscribe(&mut self, viewer: ViewerId, id: u16, warm: &Option<WarmEditor>) {
        let window = self.windows.get_mut(&id).unwrap();
        let was_controller = window.subscriptions.controller() == Some(viewer);
        if !window.subscriptions.remove(viewer) {
            return;
        }
        if window.subscriptions.is_empty() {
            window.stop(warm).await;
            return;
        }
        if let Some(control) = &window.capture {
            control.set_rate(window.subscriptions.capture_rate());
        }
        if was_controller {
            if let Some(input) = &window.input {
                // Release a drag before the next viewer can send pointer input.
                let _ = input
                    .commands
                    .send(Operation::Subscribe { active: false })
                    .await;
            }
            if let Some(controller) = window.subscriptions.controller() {
                self.viewers.send_control(controller, id, true);
            }
        }
    }

    async fn leave(&mut self, viewer: ViewerId, warm: &Option<WarmEditor>) {
        self.viewers.remove(viewer);
        for id in self.windows.keys().copied().collect::<Vec<_>>() {
            self.unsubscribe(viewer, id, warm).await;
        }
    }

    async fn close(&mut self, id: u16, warm: &mut Option<WarmEditor>) {
        let window = self.windows.get_mut(&id).unwrap();
        window
            .subscriptions
            .send_to_all(&mut self.viewers, closed(id));
        window.subscriptions.clear();
        window.stop(warm).await;
        window.linux.take();
        if window.entry.bundle.is_some() && !window.entry.deferred_linux()
            && let Some(previous) = warm.as_mut()
        {
            previous.invalidate(id);
        }
    }

    fn parameter(&mut self, id: u16, parameter: u32, value: f32) {
        // Only the controller writes native edits back. Other viewers receive
        // the resulting rack value through the regular status WebSocket.
        if let Some(controller) = self.windows[&id].subscriptions.controller() {
            self.viewers.send(
                controller,
                json(serde_json::json!({
                    "editor": id, "parameter": parameter, "value": value,
                })),
            );
        }
    }

    async fn update(&mut self, update: Update, warm: &mut Option<WarmEditor>) {
        match update {
            Update::Pixels {
                id,
                generation,
                bytes,
                kind,
            } => {
                let window = self.windows.get_mut(&id).unwrap();
                if window.capture_matches(generation) {
                    window.subscriptions.send_frame(
                        &mut self.viewers,
                        Message::Binary(bytes),
                        kind,
                    );
                }
            }
            Update::Closed(id, generation) if self.windows[&id].capture_matches(generation) => {
                self.close(id, warm).await;
            }
            Update::Parameter(id, generation, parameter, value)
                if self.windows[&id].capture_matches(generation) =>
            {
                self.parameter(id, parameter, value)
            }
            _ => {}
        }
    }
}

pub(super) async fn run(
    mut commands: mpsc::Receiver<Event>,
    mut editors: Vec<Editor>,
    mut windows_enabled: Option<watch::Receiver<super::windows_setting::Preference>>,
    engine: Engine,
    live: Option<LiveCatalog>,
) {
    let preference = windows_enabled.as_mut().map(|settings| *settings.borrow_and_update());
    if preference.is_some_and(|(enabled, _)| !enabled) {
        editors.retain(|editor| editor.bundle.is_none() || editor.deferred_linux());
    }
    let catalog = json(serde_json::json!({
        "editors": &editors,
        "sharedWindows": editors.iter().any(Editor::shared_windows),
    }));
    let local_warm = tokio::sync::Mutex::new(None);
    let mut warm = if editors.iter().any(|editor| editor.bundle.is_some() && !editor.deferred_linux()) {
        warm::WARM.lock().await
    } else {
        local_warm.lock().await
    };
    let (updates, mut incoming) = mpsc::channel(UPDATE_QUEUE);
    let mut shared_edits = windows_host::subscribe();
    let mut windows_by_class = HashMap::new();
    for editor in editors.iter().filter(|editor| editor.shared_windows()) {
        *windows_by_class.entry(editor.class_id.clone()).or_default() += 1;
    }
    let has_linux = editors.iter().any(Editor::deferred_linux);
    let mut rack_poll = interval(RACK_POLL_INTERVAL);
    rack_poll.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let rack_engine = engine.clone();
    let mut session = Session {
        engine,
        windows_backend: preference.map_or_else(crate::settings::WindowsBackend::default_runtime, |(_, backend)| backend),
        windows_by_class: Arc::new(windows_by_class),
        viewers: Viewers::default(),
        windows: editors
            .into_iter()
            .map(|editor| {
                if editor.bundle.is_none()
                    && let Err(error) = editor.place_on_shared_display(i32::from(editor.id) - 1)
                {
                    eprintln!("VST3 editor preview {} placement: {error}", editor.id);
                }
                (editor.id, Window::new(editor))
            })
            .collect(),
        updates,
        captures: JoinSet::new(),
        opening: JoinSet::new(),
        linux_opening: JoinSet::new(),
    };
    let mut catalog_changed = false;
    loop {
        tokio::select! {
            _ = setting_changed(&mut windows_enabled) => break,
            _ = rack_poll.tick(), if has_linux || live.is_some() => {
                if let Some((path, entries)) = &live
                    && catalog::read_scan(path).await.is_some_and(|next| next != *entries)
                {
                    catalog_changed = true;
                    break;
                }
                if has_linux && let Some(status) = rack_engine.status().await {
                    session.reconcile_linux(&status, &mut warm).await;
                }
            }
            Some(Ok((id, editor))) = session.linux_opening.join_next(), if !session.linux_opening.is_empty() => {
                session.linux_ready(id, editor, &mut warm).await;
            }
            event = commands.recv() => match event {
                Some(Event::Join(id, viewer)) => {
                    session.viewers.insert(id, viewer);
                    session.viewers.send(id, catalog.clone());
                }
                Some(Event::Leave(id)) => session.leave(id, &warm).await,
                Some(Event::Command(id, command)) => {
                    tokio::select! {
                        biased;
                        _ = setting_changed(&mut windows_enabled) => break,
                        _ = session.command(id, command, &mut warm) => {}
                    }
                }
                None => break,
            },
            Some(update) = incoming.recv() => session.update(update, &mut warm).await,
            edit = shared_edits.recv() => {
                if let Ok((id, parameter, value)) = edit
                    && session.windows.get(&id).is_some_and(|window| window.shared.is_some())
                {
                    session.parameter(id, parameter, value);
                }
            }
            _ = session.captures.join_next(), if !session.captures.is_empty() => {}
            Some(Ok((id, editor))) = session.opening.join_next(), if !session.opening.is_empty() => {
                session.shared_ready(id, editor, &mut warm).await;
            }
        }
        for id in session.viewers.take_failed() {
            session.leave(id, &warm).await;
        }
    }
    drop(session.viewers);
    drop(incoming);
    session.linux_opening.abort_all();
    session.opening.abort_all();
    while let Some(opened) = session.opening.join_next().await {
        if let Ok((_, Ok(editor))) = opened {
            let _ = editor.set_visible(false);
        }
    }
    for window in session.windows.values_mut() {
        if window.visible || window.input.is_some() || window.shared.is_some() {
            window.stop(&warm).await;
        }
    }
    session.captures.join_all().await;
    if catalog_changed || windows_enabled.as_ref().is_some_and(|setting| Some(*setting.borrow()) != preference) {
        warm.take();
        windows_host::HOST.lock().await.take();
    }
    drop(warm);
    commands.close();
}

fn editor_cache_limit(status: Option<&Status>, configured: &HashMap<String, usize>) -> usize {
    let Some(status) = status else {
        return configured.values().sum::<usize>().min(MAX_EDITORS);
    };
    let Some(rack) = status.effect_rack.as_ref() else {
        return configured.values().sum::<usize>().min(MAX_EDITORS);
    };
    status
        .effect_plugins
        .iter()
        .filter_map(|plugin| {
            let available = configured.get(&plugin.id.to_ascii_uppercase())?;
            let loaded = rack
                .slots
                .iter()
                .filter(|slot| slot.kind == plugin.kind)
                .count();
            Some(loaded.min(*available))
        })
        .sum::<usize>()
        .min(MAX_EDITORS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::wire::{Plugin, Rack, RackSlot};

    #[test]
    fn editor_cache_counts_loaded_instances_up_to_configured_previews() {
        let configured = HashMap::from([("TAL".into(), 2), ("VALHALLA".into(), 1)]);
        let mut status = Status {
            effect_plugins: vec![
                Plugin {
                    id: "tal".into(),
                    kind: 7,
                    ..Default::default()
                },
                Plugin {
                    id: "valhalla".into(),
                    kind: 9,
                    ..Default::default()
                },
            ],
            effect_rack: Some(Rack {
                slots: [7, 7, 7, 1]
                    .into_iter()
                    .map(|kind| RackSlot {
                        kind,
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(editor_cache_limit(Some(&status), &configured), 2);
        status.effect_rack.as_mut().unwrap().slots.clear();
        assert_eq!(editor_cache_limit(Some(&status), &configured), 0);
        assert_eq!(editor_cache_limit(None, &configured), 3);
    }
}

async fn setting_changed(setting: &mut Option<watch::Receiver<super::windows_setting::Preference>>) {
    if let Some(setting) = setting {
        let _ = setting.changed().await;
    } else {
        std::future::pending::<()>().await;
    }
}

fn json(value: serde_json::Value) -> Message {
    Message::Text(value.to_string().into())
}

fn starting(id: u16) -> Message {
    json(serde_json::json!({"starting": id}))
}

fn closed(id: u16) -> Message {
    json(serde_json::json!({"closed": id}))
}
