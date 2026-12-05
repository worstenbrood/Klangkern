use axum::{
    body::Bytes,
    extract::{Query, State, ws::WebSocketUpgrade},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use tokio::sync::{Mutex, Semaphore, mpsc};

mod capture;
mod catalog;
mod interaction;
mod session;
mod socket;
mod viewers;
mod warm;
mod windows_host;
mod windows_setting;

const PROTOCOL: &str = "klangkern-editor-v2";
const WINDOWS_ENV: &str = "KLANGKERN_EDITOR_WINDOWS";
const DEFAULT_FRAME_RATE: u16 = 30;
const FRAME_RATE_RANGE: std::ops::RangeInclusive<u16> = 5..=60;
const SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);
const MAX_VIEWERS: usize = 8;
const MAX_COMMAND_BYTES: usize = 1024;
static VIEWERS: Semaphore = Semaphore::const_new(MAX_VIEWERS);
static SESSION: Mutex<Option<mpsc::Sender<session::Event>>> = Mutex::const_new(None);

type ViewerId = u64;

#[derive(Deserialize)]
pub(super) struct PreviewOptions {
    fps: Option<u16>,
    #[serde(default)]
    controls: bool,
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
    let Ok(config) = std::env::var(WINDOWS_ENV) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !same_origin(&headers)
        || !headers
            .get(header::SEC_WEBSOCKET_PROTOCOL)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|protocols| protocols.split(',').any(|value| value.trim() == PROTOCOL))
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Ok(viewer) = VIEWERS.try_acquire() else {
        return StatusCode::TOO_MANY_REQUESTS.into_response();
    };
    let mut current = SESSION.lock().await;
    let session = if let Some(session) = current.as_ref().filter(|session| !session.is_closed()) {
        session.clone()
    } else {
        let Some(editors) = catalog::parse_editors(&config) else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let windows_enabled = if editors.iter().any(|editor| editor.bundle.is_some()) {
            Some(windows_setting::subscribe(app.settings).await)
        } else {
            None
        };
        let (sender, receiver) = mpsc::channel(session::COMMAND_QUEUE);
        tokio::spawn(session::run(receiver, editors, windows_enabled, app.engine));
        *current = Some(sender.clone());
        sender
    };
    drop(current);
    upgrade
        .protocols([PROTOCOL])
        .max_message_size(MAX_COMMAND_BYTES)
        .on_upgrade(move |connection| async move {
            let _viewer = viewer;
            socket::serve(connection, session, fps, options.controls).await;
        })
}

fn same_origin(headers: &HeaderMap) -> bool {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    host.is_some_and(|host| {
        origin.is_some_and(|origin| {
            ["http://", "https://"].iter().any(|scheme| {
                origin
                    .strip_prefix(scheme)
                    .is_some_and(|authority| authority.eq_ignore_ascii_case(host))
            })
        })
    })
}

pub(super) enum Update {
    Pixels {
        id: u16,
        generation: u64,
        bytes: Bytes,
        kind: FrameKind,
    },
    Closed(u16, u64),
    Parameter(u16, u64, u32, f32),
}

pub(super) enum FrameKind {
    Delta,
    Full,
    Baseline,
}
