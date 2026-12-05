use super::Device;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(in crate::settings) struct Runtime {
    pub(in crate::settings) active: Option<String>,
    pub(in crate::settings) error: Option<String>,
    pub(in crate::settings) last_good: Option<Device>,
    pub(in crate::settings) vst3_directory: Option<String>,
    pub(in crate::settings) vst3_revision: Option<Uuid>,
    pub(in crate::settings) vst3_error: Option<String>,
    pub(in crate::settings) vst3_bundle_kinds: BTreeMap<String, Vec<u32>>,
}
