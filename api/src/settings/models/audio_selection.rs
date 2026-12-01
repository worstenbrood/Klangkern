use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(in crate::settings) struct AudioSelection {
    pub(in crate::settings) id: Option<String>,
    pub(in crate::settings) sample_rate: Option<u32>,
    pub(in crate::settings) buffer_size: Option<u32>,
    pub(in crate::settings) bit_depth: Option<u32>,
}
