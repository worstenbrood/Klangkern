use super::{FRAME_RATE_RANGE, FrameKind, ViewerId};
use axum::extract::ws::Message;
use std::collections::{HashMap, HashSet};
use tokio::sync::mpsc;

pub(super) struct Viewer {
    pub fps: u16,
    pub controls: bool,
    pub messages: mpsc::Sender<Message>,
}

#[derive(Default)]
pub(super) struct Viewers {
    connections: HashMap<ViewerId, Viewer>,
    failed: HashSet<ViewerId>,
}

impl Viewers {
    pub fn insert(&mut self, id: ViewerId, viewer: Viewer) {
        self.connections.insert(id, viewer);
    }

    pub fn remove(&mut self, id: ViewerId) {
        self.connections.remove(&id);
    }

    pub fn fps(&self, id: ViewerId) -> Option<u16> {
        self.connections.get(&id).map(|viewer| viewer.fps)
    }

    pub fn send(&mut self, id: ViewerId, message: Message) {
        if let Some(viewer) = self.connections.get(&id)
            && !self.failed.contains(&id)
            && viewer.messages.try_send(message).is_err()
        {
            // Dropping a delta would leave that viewer's canvas out of sync.
            self.failed.insert(id);
        }
    }

    pub fn take_failed(&mut self) -> HashSet<ViewerId> {
        std::mem::take(&mut self.failed)
    }

    pub fn send_control(&mut self, viewer: ViewerId, editor: u16, interactive: bool) {
        if self
            .connections
            .get(&viewer)
            .is_some_and(|viewer| viewer.controls)
        {
            self.send(
                viewer,
                Message::Text(
                    serde_json::json!({"controller": editor, "interactive": interactive})
                        .to_string()
                        .into(),
                ),
            );
        }
    }
}

#[derive(Default)]
pub(super) struct Subscriptions {
    // In subscription order. Only the first viewer controls the editor.
    viewers: Vec<Subscription>,
}

struct Subscription {
    viewer: ViewerId,
    fps: u16,
    needs_frame: bool,
}

impl Subscriptions {
    pub fn is_empty(&self) -> bool {
        self.viewers.is_empty()
    }

    pub fn controller(&self) -> Option<ViewerId> {
        self.viewers.first().map(|viewer| viewer.viewer)
    }

    pub fn add(&mut self, viewer: ViewerId, fps: u16) -> bool {
        if self.viewers.iter().any(|entry| entry.viewer == viewer) {
            return false;
        }
        self.viewers.push(Subscription {
            viewer,
            fps,
            needs_frame: true,
        });
        true
    }

    pub fn remove(&mut self, viewer: ViewerId) -> bool {
        let Some(index) = self.viewers.iter().position(|entry| entry.viewer == viewer) else {
            return false;
        };
        self.viewers.remove(index);
        true
    }

    pub fn clear(&mut self) {
        self.viewers.clear();
    }

    pub fn capture_rate(&self) -> u16 {
        self.viewers
            .iter()
            .map(|viewer| viewer.fps)
            .max()
            .unwrap_or(*FRAME_RATE_RANGE.start())
    }

    pub fn send_to_all(&self, viewers: &mut Viewers, message: Message) {
        for entry in &self.viewers {
            viewers.send(entry.viewer, message.clone());
        }
    }

    pub fn send_frame(&mut self, viewers: &mut Viewers, message: Message, kind: FrameKind) {
        for entry in &mut self.viewers {
            let deliver = match kind {
                FrameKind::Full => true,
                FrameKind::Delta => !entry.needs_frame,
                FrameKind::Baseline => entry.needs_frame,
            };
            if deliver {
                viewers.send(entry.viewer, message.clone());
                entry.needs_frame = false;
            }
        }
    }
}
