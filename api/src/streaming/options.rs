use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Options {
    pub(super) configuration: String,
    pub(super) delta: String,
    pub(super) rack_delta: String,
}
