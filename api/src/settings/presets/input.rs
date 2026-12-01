use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub(in crate::settings) struct Input {
    pub(in crate::settings) gain: f32,
    pub(in crate::settings) port: String,
}
