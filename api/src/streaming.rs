use axum::{
    extract::{
        Query, State,
        ws::{Message, WebSocket, WebSocketUpgrade, rejection::WebSocketUpgradeRejection},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    sync::watch,
    time::{MissedTickBehavior, interval, timeout},
};

use crate::{App, endpoints::project, engine::Engine, settings::Settings};

#[derive(Clone)]
pub struct StatusStream(Arc<watch::Sender<Option<Arc<Value>>>>);

impl StatusStream {
    pub fn start(engine: Engine, settings: Arc<Settings>) -> Self {
        let (sender, _) = watch::channel(None);
        let sender = Arc::new(sender);
        let owner = Arc::downgrade(&sender);
        tokio::spawn(async move {
            let mut tick = interval(Duration::from_millis(100));
            tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
            let mut cpu = CpuLoad::default();
            loop {
                tick.tick().await;
                let Some(publisher) = owner.upgrade() else {
                    return;
                };
                if publisher.receiver_count() == 0 {
                    if publisher.borrow().is_some() {
                        publisher.send_replace(None);
                    }
                    continue;
                }
                let status = engine.status().await;
                let configuration = settings.version().await;
                let snapshot = match status {
                    Some(status) => project(&status, cpu.sample().await, Some(configuration)),
                    None => json!({"configuration": configuration}),
                };
                let _ = publisher.send(Some(Arc::new(snapshot)));
            }
        });
        Self(sender)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Options {
    configuration: String,
    delta: String,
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
    let mut receiver = app.stream.0.subscribe();
    receiver.mark_unchanged();
    upgrade.on_upgrade(move |socket| send_updates(socket, receiver, options))
}

async fn send_updates(
    mut socket: WebSocket,
    mut receiver: watch::Receiver<Option<Arc<Value>>>,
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
                let payload = if options.delta == "1" {
                    delta(previous.as_deref(), &snapshot)
                } else if options.configuration != "1" && snapshot.get("channels").is_none() {
                    Some(Value::Null)
                } else {
                    Some((*snapshot).clone())
                };
                if let Some(payload) = payload {
                    let send = socket.send(Message::Text(payload.to_string().into()));
                    if !timeout(Duration::from_secs(2), send).await.is_ok_and(|result| result.is_ok()) { return; }
                    previous = Some(snapshot);
                }
            }
        }
    }
}

fn delta(previous: Option<&Value>, current: &Value) -> Option<Value> {
    let Some(previous) = previous else {
        return Some(current.clone());
    };
    let before = previous["channels"].as_array();
    let after = current["channels"].as_array();
    if before.map(Vec::len) != after.map(Vec::len)
        || previous["deviceProfile"] != current["deviceProfile"]
    {
        return Some(current.clone());
    }
    let fields = changed(previous, current, true);
    let mut channels = Vec::new();
    if let (Some(before), Some(after)) = (before, after) {
        for (before, after) in before.iter().zip(after) {
            if before["id"] != after["id"] {
                return Some(current.clone());
            }
            let mut fields = changed(before, after, false);
            if !fields.is_empty() {
                fields.insert("id".into(), after["id"].clone());
                channels.push(fields);
            }
        }
    }
    match (fields.is_empty(), channels.is_empty()) {
        (true, true) => None,
        (_, true) => Some(json!({"delta": fields})),
        _ => Some(json!({"delta": fields, "channelChanges": channels})),
    }
}

fn changed(previous: &Value, current: &Value, skip_channels: bool) -> Map<String, Value> {
    current
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| {
            !(skip_channels && *key == "channels") && previous.get(*key) != Some(*value)
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

#[derive(Default)]
struct CpuLoad {
    last_attempt: Option<Instant>,
    previous: Option<(u64, u64)>,
    load: Option<f64>,
}

impl CpuLoad {
    async fn sample(&mut self) -> Option<f64> {
        if self
            .last_attempt
            .is_some_and(|last| last.elapsed() < Duration::from_secs(1))
        {
            return self.load;
        }
        self.last_attempt = Some(Instant::now());
        let next = read_counters().await;
        self.load = match (self.previous, next) {
            (Some((total, idle)), Some((next_total, next_idle)))
                if next_total > total && next_idle >= idle =>
            {
                let elapsed = next_total - total;
                Some(100.0 * (elapsed - (next_idle - idle).min(elapsed)) as f64 / elapsed as f64)
            }
            _ => None,
        };
        self.previous = next;
        self.load
    }
}

async fn read_counters() -> Option<(u64, u64)> {
    let file = tokio::fs::read_to_string("/proc/stat").await.ok()?;
    let mut counters = file.lines().next()?.split_whitespace();
    if counters.next()? != "cpu" {
        return None;
    }
    let values: Vec<u64> = counters
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if values.len() != 8 {
        return None;
    }
    Some((values.iter().sum(), values[3] + values[4]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_uses_last_delivered_snapshot_and_resets_on_layout_changes() {
        let before =
            json!({"deviceProfile": "A", "channels": [{"id": 1, "gain": 1, "mute": true}]});
        let after =
            json!({"deviceProfile": "A", "channels": [{"id": 1, "gain": 2, "mute": false}]});
        assert_eq!(delta(None, &before), Some(before.clone()));
        assert_eq!(delta(Some(&before), &before), None);
        assert_eq!(
            delta(Some(&before), &after),
            Some(json!({
                "delta": {}, "channelChanges": [{"id": 1, "gain": 2, "mute": false}]
            }))
        );
        let offline = json!({"configuration": {"audio": 2}});
        assert_eq!(delta(Some(&after), &offline), Some(offline));
    }
}
