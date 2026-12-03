use super::{options::Options, status_stream::Snapshot, worker_stream::WorkerStream};
use crate::App;
use axum::{
    extract::{
        Query, State,
        ws::{
            Message, Utf8Bytes, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection,
        },
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::{future::pending, sync::Arc, time::Duration};
use tokio::{sync::watch, time::timeout};

const ENABLED_QUERY_FLAG: &str = "1";
const SEND_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CLIENT_MESSAGE_BYTES: usize = 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkerSubscription {
    worker_status: bool,
}

pub async fn connect(
    State(app): State<App>,
    headers: HeaderMap,
    Query(options): Query<Options>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    let Ok(upgrade) = upgrade else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    if let Some(origin) = headers.get(header::ORIGIN) {
        let host = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok())
            .unwrap_or_default();
        if !origin.as_bytes().is_empty()
            && !origin
                .as_bytes()
                .eq_ignore_ascii_case(format!("http://{host}").as_bytes())
        {
            return StatusCode::FORBIDDEN.into_response();
        }
    }
    let mut receiver = app.stream.subscribe();
    receiver.mark_unchanged();
    upgrade
        .max_message_size(MAX_CLIENT_MESSAGE_BYTES)
        .on_upgrade(move |socket| send_updates(socket, receiver, app.stream.workers, options))
}

async fn send_updates(
    mut socket: WebSocket,
    mut receiver: watch::Receiver<Option<Arc<Snapshot>>>,
    workers: WorkerStream,
    options: Options,
) {
    let mut previous = None;
    let mut worker_updates: Option<watch::Receiver<Option<Utf8Bytes>>> = None;
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                Some(Ok(Message::Text(text))) => {
                    let Ok(subscription) = serde_json::from_str::<WorkerSubscription>(text.as_str()) else { return; };
                    if subscription.worker_status {
                        worker_updates.get_or_insert_with(|| workers.subscribe());
                    } else {
                        worker_updates = None;
                    }
                }
                _ => return,
            },
            payload = next_worker_update(&mut worker_updates) => {
                if let Some(payload) = payload {
                    let send = socket.send(Message::Text(payload));
                    if !timeout(SEND_TIMEOUT, send).await.is_ok_and(|result| result.is_ok()) { return; }
                }
            },
            result = receiver.changed() => {
                if result.is_err() { return; }
                let Some(snapshot) = receiver.borrow_and_update().clone() else { continue; };
                let payload = if options.delta == ENABLED_QUERY_FLAG {
                    snapshot.update(previous.as_ref(), options.rack_delta == ENABLED_QUERY_FLAG)
                } else if options.configuration != ENABLED_QUERY_FLAG && snapshot.value.get("channels").is_none() {
                    Some("null".into())
                } else {
                    Some(snapshot.full())
                };
                if let Some(payload) = payload {
                    let send = socket.send(Message::Text(payload));
                    if !timeout(SEND_TIMEOUT, send).await.is_ok_and(|result| result.is_ok()) { return; }
                    previous = Some(snapshot);
                }
            }
        }
    }
}

async fn next_worker_update(
    updates: &mut Option<watch::Receiver<Option<Utf8Bytes>>>,
) -> Option<Utf8Bytes> {
    let Some(receiver) = updates.as_mut() else {
        return pending().await;
    };
    if receiver.changed().await.is_err() {
        *updates = None;
        return None;
    }
    receiver.borrow_and_update().clone()
}
