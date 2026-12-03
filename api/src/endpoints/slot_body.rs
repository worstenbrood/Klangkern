use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SlotBody {
    #[serde(default)]
    pub(super) kind: u32,
    #[serde(default)]
    pub(super) sources: u32,
    #[serde(default)]
    pub(super) bypass: bool,
    pub(super) parameters: Vec<f32>,
    pub(super) wet: Option<f32>,
    pub(super) right_sources: Option<u32>,
    #[serde(default)]
    pub(super) extended_sources: Vec<u32>,
    #[serde(default)]
    pub(super) extended_right_sources: Vec<u32>,
    pub(super) color_hue: Option<u32>,
}
