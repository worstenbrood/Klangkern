use std::io;

#[derive(Debug)]
pub(in crate::settings) enum PresetError {
    Conflict(String),
    Storage,
    Recovery,
}

pub(super) fn rejected(detail: impl Into<String>) -> PresetError {
    PresetError::Conflict(detail.into())
}

impl From<io::Error> for PresetError {
    fn from(_: io::Error) -> Self {
        Self::Storage
    }
}
