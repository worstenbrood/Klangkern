use super::{Device, PortProfile, Vst3Configuration};
use crate::engine::limits::{DEFAULT_RACK_LIMIT, RACK_SLOTS};
use crate::settings::presets::SavedPreset;
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(in crate::settings) struct Configuration {
    pub(in crate::settings) device: Option<Device>,
    pub(in crate::settings) port_profiles: Option<BTreeMap<String, PortProfile>>,
    pub(in crate::settings) patchbays: Option<BTreeMap<String, BTreeMap<String, JsonValue>>>,
    pub(in crate::settings) presets: Option<BTreeMap<Uuid, SavedPreset>>,
    pub(in crate::settings) vst3: Option<Vst3Configuration>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::settings) catalog_revision: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::settings) effect_rack_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(in crate::settings) windows_vst3_backend: Option<crate::settings::WindowsBackend>,
    pub(in crate::settings) windows_vst3_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(in crate::settings) windows_vst3_kinds: Vec<u32>,
}

impl Configuration {
    pub(in crate::settings) fn windows_backend(&self) -> crate::settings::WindowsBackend {
        self.windows_vst3_backend.unwrap_or_else(crate::settings::WindowsBackend::default_runtime)
    }

    pub(in crate::settings) fn effect_rack_limit(&self) -> u32 {
        self.effect_rack_limit.unwrap_or(DEFAULT_RACK_LIMIT).clamp(1, RACK_SLOTS)
    }

    pub(in crate::settings) fn patchbay(
        &mut self,
        device: &str,
    ) -> &mut BTreeMap<String, JsonValue> {
        self.patchbays
            .get_or_insert_default()
            .entry(device.to_owned())
            .or_default()
    }

    pub(in crate::settings) fn ports(&mut self, device: &str) -> &mut PortProfile {
        self.port_profiles
            .get_or_insert_default()
            .entry(device.to_owned())
            .or_default()
    }
}
