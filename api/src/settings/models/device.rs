use crate::{
    settings::BIT_DEPTHS, settings::BUFFER_SIZES, settings::DEFAULT_BUFFER_SIZE,
    settings::DEFAULT_SAMPLE_RATE, settings::SAMPLE_RATES,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(in crate::settings) struct Device {
    pub(in crate::settings) id: String,
    pub(in crate::settings) pcm: String,
    pub(in crate::settings) label: String,
    pub(in crate::settings) capture: bool,
    pub(in crate::settings) playback: bool,
    pub(in crate::settings) revision: Option<Uuid>,
    pub(in crate::settings) sample_rate: u32,
    pub(in crate::settings) buffer_size: u32,
    pub(in crate::settings) bit_depth: u32,
}

impl Default for Device {
    fn default() -> Self {
        Self {
            id: String::new(),
            pcm: String::new(),
            label: String::new(),
            capture: false,
            playback: false,
            revision: None,
            sample_rate: DEFAULT_SAMPLE_RATE,
            buffer_size: DEFAULT_BUFFER_SIZE,
            bit_depth: crate::settings::DEFAULT_BIT_DEPTH,
        }
    }
}

impl Device {
    pub(in crate::settings) fn same_audio(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| {
            self.id == other.id
                && self.sample_rate == other.sample_rate
                && self.buffer_size == other.buffer_size
                && self.bit_depth == other.bit_depth
        })
    }

    pub(in crate::settings) fn set_format(&mut self, rate: u32, buffer: u32, bits: u32) -> bool {
        if !(SAMPLE_RATES.contains(&rate)
            && BUFFER_SIZES.contains(&buffer)
            && BIT_DEPTHS.contains(&bits))
        {
            return false;
        }
        self.sample_rate = rate;
        self.buffer_size = buffer;
        self.bit_depth = bits;
        true
    }
}
