use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Options {
    pub(super) configuration: String,
    pub(super) delta: String,
}
