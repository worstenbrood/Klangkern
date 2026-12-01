use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Deserialize, Serialize)]
pub(in crate::settings) struct Vst3Configuration {
    pub(in crate::settings) directory: String,
    pub(in crate::settings) revision: Uuid,
}
