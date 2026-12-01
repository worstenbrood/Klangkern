use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub(in crate::settings) struct PortProfile {
    pub(in crate::settings) capture: BTreeMap<u32, String>,
    pub(in crate::settings) playback: BTreeMap<u32, String>,
}
