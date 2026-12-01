use super::{EffectsPreset, MixerPreset};
use crate::settings::AudioSelection;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use serde_json::json;
use uuid::Uuid;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::settings) struct SavedPreset {
    pub(in crate::settings) name: String,
    pub(in crate::settings) saved_at: DateTime<Utc>,
    pub(in crate::settings) audio: Option<AudioSelection>,
    pub(in crate::settings) mixer: Option<MixerPreset>,
    pub(in crate::settings) effects: Option<EffectsPreset>,
}

impl SavedPreset {
    pub(super) fn describe(&self, id: Uuid) -> JsonValue {
        json!({"id": id, "name": self.name, "savedAt": self.saved_at,
            "sections": {"audio": self.audio.is_some(), "mixer": self.mixer.is_some(), "effects": self.effects.is_some()}})
    }
}
