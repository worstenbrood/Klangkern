mod audio;
mod models;
pub mod presets;
mod responses;
mod routing;
mod store;
#[cfg(target_os = "linux")]
mod supervisor;
mod vst3;
#[cfg(target_os = "linux")]
pub(crate) mod vst3_library;

use audio::discover_devices;
pub use audio::{get_audio, save_audio};
use models::{
    AudioSelection, Configuration, Device, PortProfile, Runtime, Vst3Configuration, Vst3Folder,
};
use responses::{config_failure, conflict, unavailable};
use routing::store_rack;
pub use store::Settings;
#[cfg(target_os = "linux")]
pub(crate) use supervisor::AudioSupervisor;
pub use routing::save_effect_rack_limit;
pub(crate) use vst3::WindowsBackend;
pub use vst3::{save_vst3, save_windows_vst3};

const SAMPLE_RATES: [u32; 6] = [44100, 48000, 88200, 96000, 176400, 192000];
const BUFFER_SIZES: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
const BIT_DEPTHS: [u32; 3] = [0, 16, 32];
const DEFAULT_SAMPLE_RATE: u32 = 48000;
const DEFAULT_BUFFER_SIZE: u32 = 256;
const DEFAULT_BIT_DEPTH: u32 = 0;
const CONFIG_FILE: &str = "audio-config.json";
const RUNTIME_FILE: &str = "audio-runtime.json";
const MIXER_PATCHBAY: &str = "mixer";
const EFFECT_RACK_PATCHBAY: &str = "effectRack";
const DEFAULT_VST3_DIRECTORY: &str = "vst3";
