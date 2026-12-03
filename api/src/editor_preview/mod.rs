use axum::{
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Semaphore, mpsc, watch},
    task::JoinSet,
    time::timeout,
};

mod capture;
mod catalog;
mod interaction;
mod warm;
mod windows_host;
mod windows_setting;

const PROTOCOL: &str = "klangkern-editor-v2";
const WINDOWS_ENV: &str = "KLANGKERN_EDITOR_WINDOWS";
use catalog::{Editor, MAX_EDITORS, parse_editors};
const DEFAULT_FRAME_RATE: u16 = 30;
const FRAME_RATE_RANGE: std::ops::RangeInclusive<u16> = 5..=60;
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
static VIEWER: Semaphore = Semaphore::const_new(1);

#[derive(Deserialize)]
pub(super) struct PreviewOptions {
    fps: Option<u16>,
}

pub async fn connect(
    State(app): State<crate::App>,
    headers: HeaderMap,
    Query(options): Query<PreviewOptions>,
    upgrade: WebSocketUpgrade,
) -> Response {
    let fps = options.fps.unwrap_or(DEFAULT_FRAME_RATE);
    if !FRAME_RATE_RANGE.contains(&fps) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let frame_interval = Duration::from_secs(1) / u32::from(fps);
    let Ok(config) = std::env::var(WINDOWS_ENV) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Some(editors) = parse_editors(&config) else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    let same_origin = host.is_some_and(|host| {
        origin.is_some_and(|origin| {
            ["http://", "https://"].iter().any(|scheme| {
                origin
                    .strip_prefix(scheme)
                    .is_some_and(|authority| authority.eq_ignore_ascii_case(host))
            })
        })
    });
    let Some(protocols) = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|value| value.to_str().ok())
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    let accepts_protocol = protocols.split(',').any(|value| value.trim() == PROTOCOL);
    if !same_origin || !accepts_protocol {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(viewer) = VIEWER.try_acquire() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let windows_enabled = if editors.iter().any(|editor| editor.bundle.is_some()) {
        Some(windows_setting::subscribe(app.settings).await)
    } else {
        None
    };
    upgrade
        .protocols([PROTOCOL])
        .max_message_size(1024)
        .on_upgrade(move |socket| async move {
            let _viewer = viewer;
            stream(socket, editors, frame_interval, windows_enabled).await;
        })
}

pub(super) enum Update {
    Pixels(u16, u64, Vec<u8>),
    Closed(u16, u64),
    Parameter(u16, u32, f32),
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    timeout(SEND_TIMEOUT, socket.send(message))
        .await
        .is_ok_and(|result| result.is_ok())
}

async fn setting_changed(setting: &mut Option<watch::Receiver<bool>>) {
    if let Some(setting) = setting {
        let _ = setting.changed().await;
    } else {
        std::future::pending::<()>().await;
    }
}

async fn stream(
    mut socket: WebSocket,
    mut editors: Vec<Editor>,
    frame_interval: Duration,
    mut windows_enabled: Option<watch::Receiver<bool>>,
) {
    if windows_enabled.as_mut().is_some_and(|setting| !*setting.borrow_and_update()) {
        editors.retain(|editor| editor.bundle.is_none());
    }
    let shared_windows_available = editors.iter().any(Editor::shared_windows);
    if !send(
        &mut socket,
        Message::Text(serde_json::json!({
            "editors": &editors,
            "sharedWindows": shared_windows_available
        }).to_string().into()),
    )
    .await
    {
        return;
    }
    let (sender, mut receiver) = mpsc::channel(1);
    let local_warm = tokio::sync::Mutex::new(None);
    let local_host = tokio::sync::Mutex::new(None);
    let (mut warm, mut windows_host) = if editors.iter().any(|editor| editor.bundle.is_some()) {
        (warm::WARM.lock().await, windows_host::HOST.lock().await)
    } else {
        (local_warm.lock().await, local_host.lock().await)
    };
    let mut shared_edits = windows_host::subscribe();
    let mut shared_windows = HashMap::new();
    let mut interactions = HashMap::new();
    let mut readers = HashMap::new();
    let mut operators = HashMap::new();
    let mut windows = HashMap::new();
    let mut captures = JoinSet::new();
    for editor in editors {
        if editor.bundle.is_none() {
            if let Err(error) = editor.place_on_shared_display(i32::from(editor.id) - 1) {
                eprintln!("VST3 editor preview {} placement: {error}", editor.id);
            }
        }
        if let Some((commands, reader, operator)) = connect_input(&editor, &sender) {
            interactions.insert(editor.id, commands);
            if let Some(reader) = reader {
                readers.insert(editor.id, reader);
            }
            operators.insert(editor.id, operator);
        }
        windows.insert(editor.id, (editor, Arc::new(AtomicU64::new(0))));
    }
    loop {
        tokio::select! {
            _ = setting_changed(&mut windows_enabled) => break,
            message = socket.recv() => match message {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Text(text))) => {
                    if let Ok(command) = serde_json::from_str::<interaction::Command>(text.as_str()) {
                        if let Some((editor, subscription)) = windows.get(&command.editor) {
                            let generation = subscription.load(Ordering::Relaxed);
                            if let interaction::Operation::Subscribe { active } = command.operation {
                                if active != (generation % 2 == 1) {
                                    let display_editor = if editor.shared_windows() && active {
                                        if !send(&mut socket, Message::Text(
                                            serde_json::json!({"starting": editor.id}).to_string().into()
                                        )).await { break; }
                                        let result = tokio::select! {
                                            biased;
                                            _ = setting_changed(&mut windows_enabled) => break,
                                            result = windows_host::WindowsHost::open(&mut windows_host, editor) => result,
                                        };
                                        match result {
                                            Ok(window) => {
                                                if let Some((commands, _, operator)) = connect_input(&window, &sender) {
                                                    interactions.insert(editor.id, commands);
                                                    operators.insert(editor.id, operator);
                                                }
                                                shared_windows.entry(editor.id).insert_entry(window).into_mut()
                                            }
                                            Err(error) => {
                                                eprintln!("VST3 editor preview {}: {error}", editor.id);
                                                if !send(&mut socket, closed(editor.id)).await { break; }
                                                continue;
                                            }
                                        }
                                    } else if editor.bundle.is_some() && active {
                                        let already_open = warm.as_mut().is_some_and(|previous| previous.matches(editor));
                                        if !already_open
                                            && !send(&mut socket, Message::Text(
                                                serde_json::json!({"starting": editor.id}).to_string().into()
                                            )).await
                                        {
                                            break;
                                        }
                                        if let Some(previous) = warm.as_ref()
                                            && !already_open
                                        {
                                            let previous = &previous.editor;
                                            interactions.remove(&previous.id);
                                            if let Some(reader) = readers.remove(&previous.id) {
                                                reader.abort();
                                                let _ = reader.await;
                                            }
                                            if let Some(operator) = operators.remove(&previous.id) {
                                                let _ = operator.await;
                                            }
                                            if let Some((_, subscription)) = windows.get(&previous.id) {
                                                let generation = subscription.load(Ordering::Relaxed);
                                                if generation % 2 == 1 {
                                                    subscription.store(generation + 1, Ordering::Relaxed);
                                                    if !send(&mut socket, closed(previous.id)).await { break; }
                                                }
                                            }
                                        }
                                        let result = tokio::select! {
                                            biased;
                                            _ = setting_changed(&mut windows_enabled) => break,
                                            result = warm::WarmEditor::select(&mut warm, editor) => result,
                                        };
                                        match result {
                                            Ok(window) => {
                                                if let Err(error) = window.place_on_shared_display(0) {
                                                    eprintln!("VST3 editor preview {} placement: {error}", editor.id);
                                                    if !send(&mut socket, closed(editor.id)).await { break; }
                                                    continue;
                                                }
                                                if !interactions.contains_key(&editor.id)
                                                    && let Some((commands, reader, operator)) = connect_input(window, &sender)
                                                {
                                                    interactions.insert(editor.id, commands);
                                                    if let Some(reader) = reader { readers.insert(editor.id, reader); }
                                                    operators.insert(editor.id, operator);
                                                }
                                                window
                                            }
                                            Err(error) => {
                                                eprintln!("VST3 editor preview {}: {error}", editor.id);
                                                if !send(&mut socket, closed(editor.id)).await { break; }
                                                continue;
                                            }
                                        }
                                    } else {
                                        shared_windows.get(&editor.id).unwrap_or_else(|| current_editor(editor, &warm))
                                    };
                                    let generation = generation + 1;
                                    subscription.store(generation, Ordering::Relaxed);
                                    if let Err(error) = display_editor.set_visible(active) {
                                        eprintln!("VST3 editor preview {}: {error}", editor.id);
                                        subscription.store(generation + (generation % 2), Ordering::Relaxed);
                                        if editor.bundle.is_some() && let Some(previous) = warm.as_mut() {
                                            previous.invalidate(editor.id);
                                        }
                                        if active && !send(&mut socket, closed(editor.id)).await { break; }
                                        continue;
                                    }
                                    if active {
                                        if captures.len() >= MAX_EDITORS * 2 { break; }
                                        let sender = sender.clone();
                                        let subscription = subscription.clone();
                                        let (display, window, id) = (display_editor.display.clone(), display_editor.window, editor.id);
                                        captures.spawn_blocking(move || {
                                            let active = || subscription.load(Ordering::Relaxed) == generation;
                                            if let Err(error) = capture::run(&display, window, id, generation, frame_interval, &sender, active) {
                                                eprintln!("VST3 editor preview {id}: {error}");
                                            }
                                            if active() {
                                                let _ = sender.blocking_send(Update::Closed(id, generation));
                                            }
                                        });
                                    } else if editor.shared_windows() {
                                        shared_windows.remove(&editor.id);
                                        interactions.remove(&editor.id);
                                        if let Some(operator) = operators.remove(&editor.id) { let _ = operator.await; }
                                    } else if let Some(destination) = interactions.get(&command.editor) {
                                        if timeout(SEND_TIMEOUT, destination.send(command.operation)).await.is_err() { break; }
                                    }
                                }
                            } else if generation % 2 == 1 && let Some(destination) = interactions.get(&command.editor) {
                                if timeout(SEND_TIMEOUT, destination.send(command.operation)).await.is_err() { break; }
                            }
                        }
                    }
                }
                _ => break,
            },
            update = receiver.recv() => {
                let message = match update {
                    Some(Update::Pixels(id, generation, patch))
                        if windows[&id].1.load(Ordering::Relaxed) == generation => Message::Binary(patch.into()),
                    Some(Update::Closed(id, generation))
                        if windows[&id].1.load(Ordering::Relaxed) == generation => {
                            let (editor, subscription) = &windows[&id];
                            subscription.store(generation + 1, Ordering::Relaxed);
                            if let Some(window) = shared_windows.remove(&id) {
                                let _ = window.set_visible(false);
                                interactions.remove(&id);
                                if let Some(operator) = operators.remove(&id) { let _ = operator.await; }
                            } else {
                                let _ = current_editor(editor, &warm).set_visible(false);
                            }
                            if editor.bundle.is_some() && let Some(previous) = warm.as_mut() {
                                previous.invalidate(id);
                            }
                            closed(id)
                        }
                    Some(Update::Parameter(editor, parameter, value))
                        if windows[&editor].1.load(Ordering::Relaxed) % 2 == 1 => Message::Text(
                        serde_json::json!({"editor": editor, "parameter": parameter, "value": value}).to_string().into()
                    ),
                    None => break,
                    _ => continue,
                };
                if !send(&mut socket, message).await { break; }
            }
            edit = shared_edits.recv() => {
                if let Ok((id, parameter, value)) = edit
                    && shared_windows.contains_key(&id)
                    && windows[&id].1.load(Ordering::Relaxed) % 2 == 1
                    && !send(&mut socket, Message::Text(serde_json::json!(
                        {"editor": id, "parameter": parameter, "value": value}
                    ).to_string().into())).await
                {
                    break;
                }
            }
            _ = captures.join_next(), if !captures.is_empty() => {}
        }
    }
    drop(receiver);
    for (editor, subscription) in windows.values() {
        if subscription.swap(0, Ordering::Relaxed) % 2 == 1 {
            let _ = shared_windows
                .get(&editor.id)
                .unwrap_or_else(|| current_editor(editor, &warm))
                .set_visible(false);
        }
    }
    drop(interactions);
    for reader in readers.into_values() {
        reader.abort();
    }
    for operator in operators.into_values() {
        let _ = operator.await;
    }
    captures.join_all().await;
}

fn current_editor<'a>(editor: &'a Editor, warm: &'a Option<warm::WarmEditor>) -> &'a Editor {
    warm.as_ref()
        .filter(|window| editor.bundle.is_some() && window.editor.id == editor.id)
        .map_or(editor, |window| &window.editor)
}

fn connect_input(
    editor: &Editor,
    sender: &mpsc::Sender<Update>,
) -> Option<(
    mpsc::Sender<interaction::Operation>,
    Option<tokio::task::JoinHandle<()>>,
    tokio::task::JoinHandle<()>,
)> {
    let base = editor.pipe.clone()?;
    let (commands, requests) = mpsc::channel(16);
    let display = editor.display.clone();
    let outputs = sender.clone();
    let id = editor.id;
    let window = editor.window;
    let input = base.clone();
    let multiplexed = editor.multiplexed().then_some(id);
    let reader = multiplexed.is_none().then(|| {
        tokio::spawn(async move {
            if let Err(error) = interaction::edits(base, id, outputs).await {
                eprintln!("VST3 editor preview {id} edit pipe: {error}");
            }
        })
    });
    let operator = tokio::task::spawn_blocking(move || {
        if let Err(error) = interaction::interact(&display, window, &input, multiplexed, requests) {
            eprintln!("VST3 editor preview {id} input: {error}");
        }
    });
    Some((commands, reader, operator))
}

fn closed(id: u16) -> Message {
    Message::Text(serde_json::json!({"closed": id}).to_string().into())
}
