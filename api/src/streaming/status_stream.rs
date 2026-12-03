use super::{
    cpu_load::CpuLoad, delta::delta, memory_usage::MemoryUsage, worker_stream::WorkerStream,
};
use crate::{
    engine::{Engine, project},
    settings::Settings,
};
use axum::extract::ws::Utf8Bytes;
use serde_json::{Value, json};
use std::{
    sync::{Arc, OnceLock, Weak},
    time::Duration,
};
use tokio::{
    sync::watch,
    time::{MissedTickBehavior, interval},
};

const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone)]
pub struct StatusStream {
    status: Arc<watch::Sender<Option<Arc<Snapshot>>>>,
    pub(super) workers: WorkerStream,
}

pub(super) struct Snapshot {
    pub(super) value: Value,
    previous: Weak<Snapshot>,
    full: OnceLock<Utf8Bytes>,
    adjacent_delta: OnceLock<Option<Utf8Bytes>>,
    adjacent_rack_delta: OnceLock<Option<Utf8Bytes>>,
}

impl Snapshot {
    pub(super) fn full(&self) -> Utf8Bytes {
        self.full
            .get_or_init(|| self.value.to_string().into())
            .clone()
    }

    pub(super) fn update(
        &self,
        previous: Option<&Arc<Self>>,
        compact_rack: bool,
    ) -> Option<Utf8Bytes> {
        let Some(previous) = previous else {
            return Some(self.full());
        };
        let encode = || {
            delta(Some(&previous.value), &self.value, compact_rack)
                .map(|value| value.to_string().into())
        };
        if Weak::as_ptr(&self.previous) == Arc::as_ptr(previous) {
            let cache = if compact_rack {
                &self.adjacent_rack_delta
            } else {
                &self.adjacent_delta
            };
            cache.get_or_init(encode).clone()
        } else {
            encode()
        }
    }
}

impl StatusStream {
    pub(super) fn subscribe(&self) -> watch::Receiver<Option<Arc<Snapshot>>> {
        self.status.subscribe()
    }

    pub fn start(engine: Engine, settings: Arc<Settings>) -> Self {
        let workers = WorkerStream::start(engine.clone());
        let (sender, _) = watch::channel(None);
        let sender = Arc::new(sender);
        let owner = Arc::downgrade(&sender);
        tokio::spawn(async move {
            let mut tick = interval(POLL_INTERVAL);
            tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
            let mut cpu = CpuLoad::default();
            let mut memory = MemoryUsage::default();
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
                let (status, configuration) = tokio::join!(engine.status(), settings.version());
                let snapshot = match status {
                    Some(status) => {
                        let (load, usage) = tokio::join!(cpu.sample(), memory.sample());
                        let mut snapshot = project(&status, load, Some(configuration));
                        snapshot["memoryUsage"] = usage;
                        snapshot
                    }
                    None => json!({"configuration": configuration}),
                };
                let previous = publisher
                    .borrow()
                    .as_ref()
                    .map(Arc::downgrade)
                    .unwrap_or_default();
                let _ = publisher.send(Some(Arc::new(Snapshot {
                    value: snapshot,
                    previous,
                    full: OnceLock::new(),
                    adjacent_delta: OnceLock::new(),
                    adjacent_rack_delta: OnceLock::new(),
                })));
            }
        });
        Self {
            status: sender,
            workers,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(gain: u32, mute: bool, previous: Weak<Snapshot>) -> Arc<Snapshot> {
        Arc::new(Snapshot {
            value: json!({"channels": [{"id": 1, "gain": gain, "mute": mute}]}),
            previous,
            full: OnceLock::new(),
            adjacent_delta: OnceLock::new(),
            adjacent_rack_delta: OnceLock::new(),
        })
    }

    #[test]
    fn skipped_snapshot_does_not_use_adjacent_delta() {
        let first = snapshot(1, false, Weak::new());
        let second = snapshot(2, false, Arc::downgrade(&first));
        let third = snapshot(2, true, Arc::downgrade(&second));
        let adjacent = third.update(Some(&second), true).unwrap();
        let skipped = third.update(Some(&first), true).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(adjacent.as_str()).unwrap()["channelChanges"],
            json!([{"id": 1, "mute": true}])
        );
        assert_eq!(
            serde_json::from_str::<Value>(skipped.as_str()).unwrap()["channelChanges"],
            json!([{"id": 1, "gain": 2, "mute": true}])
        );
    }
}
