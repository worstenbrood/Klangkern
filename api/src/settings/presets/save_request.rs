use super::Sections;
use serde::Deserialize;

#[derive(Deserialize)]
pub(in crate::settings) struct Save {
    pub(in crate::settings) name: Option<String>,
    #[serde(rename = "stereoMixer")]
    pub(in crate::settings) stereo_mixer: Option<bool>,
    #[serde(flatten)]
    pub(in crate::settings) sections: Sections,
}
