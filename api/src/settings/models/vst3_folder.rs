use serde::Deserialize;

#[derive(Deserialize)]
pub(in crate::settings) struct Vst3Folder {
    pub(in crate::settings) directory: Option<String>,
}
