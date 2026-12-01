use super::{capture_count, playback_count};
use crate::{engine::wire::Rack, engine::wire::Status};
use serde::{Deserialize, Serialize};

const SAVED_RACK_REVISION: u32 = 0;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::settings) struct EffectsPreset {
    pub(in crate::settings) capture_channels: usize,
    pub(in crate::settings) playback_channels: Option<usize>,
    pub(in crate::settings) rack: Option<Rack>,
}

impl EffectsPreset {
    pub(super) fn capture(status: &Status) -> Self {
        let rack = status.effect_rack.clone().map(|mut rack| {
            rack.revision = SAVED_RACK_REVISION;
            rack
        });
        Self {
            capture_channels: capture_count(status),
            playback_channels: Some(playback_count(status)),
            rack,
        }
    }
}
