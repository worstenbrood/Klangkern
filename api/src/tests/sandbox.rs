use crate::{App, engine::Engine, router, settings::Settings, streaming};
use axum::Router;
use std::{path::PathBuf, sync::Arc};

pub(super) struct Sandbox(pub(super) PathBuf);

impl Sandbox {
    pub(super) async fn new() -> Self {
        let path = std::env::temp_dir().join(format!("kk-{}", uuid::Uuid::new_v4().simple()));
        tokio::fs::create_dir(&path).await.unwrap();
        Self(path)
    }

    pub(super) fn router(&self) -> Router {
        let engine = Engine(self.0.join("engine.sock"));
        let settings = Arc::new(Settings::new(self.0.clone()));
        let stream = streaming::StatusStream::start(engine.clone(), settings.clone());
        router(
            App {
                engine,
                settings,
                stream,
            },
            self.0.join("web"),
        )
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
