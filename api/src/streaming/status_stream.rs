use super::cpu_load::CpuLoad;
use crate::{
    engine::{Engine, project},
    settings::Settings,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::watch,
    time::{MissedTickBehavior, interval},
};

const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone)]
pub struct StatusStream(Arc<watch::Sender<Option<Arc<Value>>>>);

impl StatusStream {
    pub(super) fn subscribe(&self) -> watch::Receiver<Option<Arc<Value>>> {
        self.0.subscribe()
    }

    pub fn start(engine: Engine, settings: Arc<Settings>) -> Self {
        let (sender, _) = watch::channel(None);
        let sender = Arc::new(sender);
        let owner = Arc::downgrade(&sender);
        tokio::spawn(async move {
            let mut tick = interval(POLL_INTERVAL);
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
