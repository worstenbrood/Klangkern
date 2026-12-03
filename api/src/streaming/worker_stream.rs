use crate::engine::Engine;
use axum::extract::ws::Utf8Bytes;
use serde_json::json;
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::watch,
    time::{MissedTickBehavior, interval},
};

const WORKER_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub(super) struct WorkerStream(Arc<watch::Sender<Option<Utf8Bytes>>>);

impl WorkerStream {
    pub fn start(engine: Engine) -> Self {
        let (sender, _) = watch::channel(None);
        let sender = Arc::new(sender);
        let owner = Arc::downgrade(&sender);
        tokio::spawn(async move {
            let mut tick = interval(WORKER_INTERVAL);
            tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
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
                let groups = sample(&engine).await;
                let payload = json!({"workerStatus": groups}).to_string();
                let _ = publisher.send(Some(payload.into()));
            }
        });
        Self(sender)
    }

    pub fn subscribe(&self) -> watch::Receiver<Option<Utf8Bytes>> {
        let mut receiver = self.0.subscribe();
        receiver.mark_changed();
        receiver
    }
}

#[cfg(target_os = "linux")]
async fn sample(engine: &Engine) -> Option<serde_json::Value> {
    crate::worker_status::sample(engine).await
}

#[cfg(not(target_os = "linux"))]
async fn sample(_: &Engine) -> Option<serde_json::Value> {
    None
}
