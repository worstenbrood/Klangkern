use super::{options::Options, status_stream::Snapshot};
use crate::App;
use axum::{
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use std::{sync::Arc, time::Duration};
use tokio::{sync::watch, time::timeout};

const ENABLED_QUERY_FLAG: &str = "1";
const SEND_TIMEOUT: Duration = Duration::from_secs(2);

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
    upgrade.on_upgrade(move |socket| send_updates(socket, receiver, options))
}

async fn send_updates(
    mut socket: WebSocket,
    mut receiver: watch::Receiver<Option<Arc<Snapshot>>>,
    options: Options,
) {
    let mut previous = None;
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                _ => return,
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
