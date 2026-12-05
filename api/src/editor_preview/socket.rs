use super::{SEND_TIMEOUT, ViewerId, interaction::Command, session::Event, viewers::Viewer};
use axum::extract::ws::{Message, WebSocket};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};

const VIEWER_QUEUE: usize = 16;
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(15);
static NEXT_VIEWER: AtomicU64 = AtomicU64::new(1);

pub(super) async fn serve(
    mut socket: WebSocket,
    session: mpsc::Sender<Event>,
    fps: u16,
    controls: bool,
) {
    let viewer: ViewerId = NEXT_VIEWER.fetch_add(1, Ordering::Relaxed);
    let (messages, mut outbound) = mpsc::channel(VIEWER_QUEUE);
    if session
        .send(Event::Join(
            viewer,
            Viewer {
                fps,
                controls,
                messages,
            },
        ))
        .await
        .is_err()
    {
        return;
    }
    let mut heartbeat = tokio::time::interval_at(
        tokio::time::Instant::now() + HEARTBEAT_INTERVAL,
        HEARTBEAT_INTERVAL,
    );
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut awaiting_pong = false;
    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                if awaiting_pong || !send(&mut socket, Message::Ping(Default::default())).await {
                    break;
                }
                awaiting_pong = true;
            }
            message = outbound.recv() => {
                if outbound.is_closed() { break; }
                let Some(message) = message else { break; };
                if !send(&mut socket, message).await {
                    break;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Ping(_))) => {}
                Some(Ok(Message::Pong(_))) => awaiting_pong = false,
                Some(Ok(Message::Text(text))) => {
                    if let Ok(command) = serde_json::from_str::<Command>(text.as_str())
                        && session.send(Event::Command(viewer, command)).await.is_err()
                    {
                        break;
                    }
                }
                _ => break,
            }
        }
    }
    let _ = session.send(Event::Leave(viewer)).await;
}

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    timeout(SEND_TIMEOUT, socket.send(message))
        .await
        .is_ok_and(|result| result.is_ok())
}
