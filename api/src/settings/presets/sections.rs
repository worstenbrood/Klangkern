use serde::Deserialize;

#[derive(Default, Deserialize)]
#[serde(default)]
pub(in crate::settings) struct Sections {
    pub(in crate::settings) audio: bool,
    pub(in crate::settings) mixer: bool,
    pub(in crate::settings) effects: bool,
}

impl Sections {
    pub(super) fn any(&self) -> bool {
        self.audio || self.mixer || self.effects
    }
}
