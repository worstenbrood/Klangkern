pub(super) const STATUS: &str = "/api/status";
pub(super) const STATUS_WS: &str = "/api/status/ws";
pub(super) const EFFECT_RACK: &str = "/api/effects/rack";
#[cfg(target_os = "linux")]
pub(super) const EFFECT_EDITOR_WS: &str = "/api/effects/editor/ws";
pub(super) const AUDIO_SETTINGS: &str = "/api/settings/audio";
pub(super) const EFFECT_RACK_SETTINGS: &str = "/api/settings/effects/rack";
pub(super) const VST3_SETTINGS: &str = "/api/settings/vst3";
#[cfg(target_os = "linux")]
pub(super) const VST3_LIBRARY: &str = "/api/settings/vst3/library";
#[cfg(target_os = "linux")]
pub(super) const VST3_LIBRARY_RESCAN: &str = "/api/settings/vst3/library/rescan";
pub(super) const WINDOWS_VST3_SETTINGS: &str = "/api/settings/vst3/windows";
pub(crate) const PRESETS: &str = "/api/presets";
pub(super) const PRESET: &str = "/api/presets/{id}";
pub(super) const PRESET_LOAD: &str = "/api/presets/{id}/load";
pub(super) const CHANNEL_PREFIX: &str = "/api/channels/{id}";

pub(super) const WEB_VIEWS: &[&str] = &[
    "/",
    "/mixer",
    "/mixer/patchbay",
    "/effects",
    "/effects/patchbay",
    "/presets",
    "/status",
    "/settings",
];
