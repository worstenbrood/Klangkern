use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub(in crate::settings) struct Output {
    pub(in crate::settings) volume: f32,
    pub(in crate::settings) mute: bool,
    pub(in crate::settings) solo: bool,
    pub(in crate::settings) source: u32,
    pub(in crate::settings) port: String,
    pub(in crate::settings) low: f32,
    pub(in crate::settings) mid: f32,
    pub(in crate::settings) high: f32,
}
