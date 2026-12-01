use crate::{engine::Engine, settings::Settings, streaming::StatusStream};
use std::sync::Arc;

#[derive(Clone)]
pub struct App {
    pub engine: Engine,
    pub settings: Arc<Settings>,
    pub stream: StatusStream,
}
