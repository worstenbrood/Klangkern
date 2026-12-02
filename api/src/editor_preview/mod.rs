use axum::{
    extract::{
        Query,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Semaphore, mpsc},
    task::JoinSet,
    time::timeout,
};

mod capture;
mod interaction;

const PROTOCOL: &str = "klangkern-editor-v2";
const WINDOWS_ENV: &str = "KLANGKERN_EDITOR_WINDOWS";
const MAX_EDITORS: usize = 8;
const DEFAULT_FRAME_RATE: u16 = 30;
const FRAME_RATE_RANGE: std::ops::RangeInclusive<u16> = 5..=60;
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
static VIEWER: Semaphore = Semaphore::const_new(1);

#[derive(Serialize)]
struct Editor {
    id: u16,
    title: String,
    #[serde(rename = "classId")]
    class_id: String,
    #[serde(skip)]
    display: String,
    #[serde(skip)]
    window: u32,
    #[serde(skip)]
    pipe: Option<String>,
}

fn parse_editors(config: &str) -> Option<Vec<Editor>> {
    let mut editors: Vec<Editor> = Vec::new();
    for (index, line) in config.lines().enumerate() {
        let mut fields = line.splitn(5, '\t');
        let display = fields.next()?;
        let window = fields.next()?;
        let class_id = fields.next()?;
        let title = fields.next()?;
        let pipe = fields.next().map(str::to_owned);
        if index >= MAX_EDITORS
            || class_id.len() != 32
            || !class_id.bytes().all(|byte| byte.is_ascii_hexdigit())
            || title.is_empty()
            || title.len() > 128
            || title.chars().any(char::is_control)
            || !display.strip_prefix(':').is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        {
            return None;
        }
        let window = window
            .strip_prefix("0x")
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .or_else(|| window.parse().ok())
            .filter(|window| *window != 0)?;
        if editors
            .iter()
            .any(|editor| editor.display == display && editor.window == window)
        {
            return None;
        }
        editors.push(Editor {
            id: index as u16 + 1,
            title: title.into(),
            class_id: class_id.to_ascii_uppercase(),
            display: display.into(),
            window,
            pipe,
        });
    }
    (!editors.is_empty()).then_some(editors)
}

#[derive(Deserialize)]
pub(super) struct PreviewOptions {
    fps: Option<u16>,
}

pub async fn connect(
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
    upgrade
        .protocols([PROTOCOL])
        .max_message_size(1024)
        .on_upgrade(move |socket| async move {
            let _viewer = viewer;
            stream(socket, editors, frame_interval).await;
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

async fn stream(mut socket: WebSocket, editors: Vec<Editor>, frame_interval: Duration) {
    if !send(
        &mut socket,
        Message::Text(serde_json::json!({"editors": &editors}).to_string().into()),
    )
    .await
    {
        return;
    }
    let (sender, mut receiver) = mpsc::channel(1);
    let mut interactions = HashMap::new();
    let mut readers = Vec::new();
    let mut operators = Vec::new();
    let mut windows = HashMap::new();
    let mut captures = JoinSet::new();
    for editor in editors {
        if let Some(base) = editor.pipe.as_ref().cloned() {
            let (commands, requests) = mpsc::channel(16);
            interactions.insert(editor.id, commands);
            let display = editor.display.clone();
            let outputs = sender.clone();
            let id = editor.id;
            let window = editor.window;
            let input = base.clone();
            readers.push(tokio::spawn(async move {
                if let Err(error) = interaction::edits(base, id, outputs).await {
                    eprintln!("VST3 editor preview {id} edit pipe: {error}");
                }
            }));
            operators.push(tokio::task::spawn_blocking(move || {
                if let Err(error) = interaction::interact(&display, window, &input, requests) {
                    eprintln!("VST3 editor preview {id} input: {error}");
                }
            }));
        }
        windows.insert(editor.id, (editor, Arc::new(AtomicU64::new(0))));
    }
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                Some(Ok(Message::Text(text))) => {
                    if let Ok(command) = serde_json::from_str::<interaction::Command>(text.as_str()) {
                        if let Some((editor, subscription)) = windows.get(&command.editor) {
                            let generation = subscription.load(Ordering::Relaxed);
                            if let interaction::Operation::Subscribe { active } = command.operation {
                                if active != (generation % 2 == 1) {
                                    let generation = generation + 1;
                                    subscription.store(generation, Ordering::Relaxed);
                                    if active {
                                        if captures.len() >= MAX_EDITORS * 2 { break; }
                                        let sender = sender.clone();
                                        let subscription = subscription.clone();
                                        let (display, window, id) = (editor.display.clone(), editor.window, editor.id);
                                        captures.spawn_blocking(move || {
                                            let active = || subscription.load(Ordering::Relaxed) == generation;
                                            if let Err(error) = capture::run(&display, window, id, generation, frame_interval, &sender, active) {
                                                eprintln!("VST3 editor preview {id}: {error}");
                                            }
                                            if active() {
                                                let _ = sender.blocking_send(Update::Closed(id, generation));
                                            }
                                        });
                                    }
                                }
                            } else if let Some(destination) = interactions.get(&command.editor) {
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
                        if windows[&id].1.load(Ordering::Relaxed) == generation => Message::Text(serde_json::json!({"closed": id}).to_string().into()),
                    Some(Update::Parameter(editor, parameter, value)) => Message::Text(
                        serde_json::json!({"editor": editor, "parameter": parameter, "value": value}).to_string().into()
                    ),
                    None => break,
                    _ => continue,
                };
                if !send(&mut socket, message).await { break; }
            }
            _ = captures.join_next(), if !captures.is_empty() => {}
        }
    }
    drop(receiver);
    for (_, subscription) in windows.values() {
        subscription.store(0, Ordering::Relaxed);
    }
    drop(interactions);
    for reader in readers {
        reader.abort();
    }
    for operator in operators {
        let _ = operator.await;
    }
    captures.join_all().await;
}
