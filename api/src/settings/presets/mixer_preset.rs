use super::{Input, Output, capture_count, playback_count};
use crate::engine::wire::Status;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::settings) struct MixerPreset {
    pub(in crate::settings) device_profile: String,
    pub(in crate::settings) inputs: Vec<Input>,
    pub(in crate::settings) outputs: Vec<Output>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::settings) stereo_mixer: Option<bool>,
}

impl MixerPreset {
    pub(in crate::settings) fn capture(status: &Status) -> Self {
        let inputs = status
            .channels
            .iter()
            .take(capture_count(status))
            .map(|channel| Input {
                gain: channel.gain,
                port: channel.capture_port.clone().unwrap_or_default(),
            })
            .collect();
        let outputs = status
            .channels
            .iter()
            .take(playback_count(status))
            .map(|channel| Output {
                volume: channel.volume,
                mute: channel.mute,
                solo: channel.solo,
                source: if channel.source as usize <= capture_count(status) {
                    channel.source
                } else {
                    crate::engine::limits::DISCONNECTED_MIXER_SOURCE
                },
                port: channel.playback_port.clone().unwrap_or_default(),
                low: channel.low,
                mid: channel.mid,
                high: channel.high,
            })
            .collect();
        Self {
            device_profile: status.device_profile.clone().unwrap_or_default(),
            inputs,
            outputs,
            stereo_mixer: None,
        }
    }
}
