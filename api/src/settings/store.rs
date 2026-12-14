use crate::{
    settings::CONFIG_FILE, settings::Configuration, settings::PortProfile, settings::Runtime,
};
use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde_json::Value as JsonValue;
use serde_json::json;
use std::{
    collections::BTreeMap, io, path::PathBuf, sync::atomic::AtomicU64, sync::atomic::Ordering,
};
use tokio::{
    fs, io::AsyncWriteExt,
    sync::{Mutex, RwLock},
};
use uuid::Uuid;

use crate::engine::limits::{DEFAULT_RACK_LIMIT, FIRST_CHANNEL, MAX_ENGINE_CHANNELS};
use std::sync::atomic::AtomicU32;

const MISSING_RUNTIME_TIMESTAMP: &str = "0001-01-01T00:00:00";
const LEGACY_AUDIO_DEVICE_FILE: &str = "audio-device.json";
const LEGACY_PORT_PROFILE_PREFIX: &str = "hardware-ports.";
const LEGACY_PORT_PROFILE_EXTENSION: &str = ".conf";
const LEGACY_PORT_FIELDS: usize = 3;
const CONFIG_TEMP_PREFIX: &str = "audio-config";
const CONFIG_TEMP_EXTENSION: &str = "tmp";

#[cfg(target_os = "linux")]
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WindowsVst3Preference {
    windows_vst3_enabled: Option<bool>,
    windows_vst3_backend: Option<super::WindowsBackend>,
}

pub struct Settings {
    pub(crate) directory: PathBuf,
    pub writes: Mutex<()>,
    pub(super) audio_version: AtomicU64,
    pub(super) presets_version: AtomicU64,
    pub(super) effect_rack_limit: AtomicU32,
    hidden_windows_vst3_kinds: RwLock<Vec<u32>>,
}

impl Settings {
    #[cfg(target_os = "linux")]
    pub(crate) fn configuration_path(&self) -> PathBuf {
        self.directory.join(CONFIG_FILE)
    }

    #[cfg(target_os = "linux")]
    pub(crate) async fn windows_preview_preference(&self) -> (bool, super::WindowsBackend) {
        let bytes = fs::read(self.configuration_path()).await;
        let backend = bytes.as_ref().ok()
            .and_then(|bytes| serde_json::from_slice::<WindowsVst3Preference>(bytes).ok())
            .and_then(|config| config.windows_vst3_backend)
            .unwrap_or_else(super::WindowsBackend::default_runtime);
        (Self::allow_windows_vst3(bytes), backend)
    }

    #[cfg(target_os = "linux")]
    pub(crate) async fn windows_vst3_enabled(&self) -> bool {
        Self::allow_windows_vst3(fs::read(self.configuration_path()).await)
    }

    #[cfg(target_os = "linux")]
    pub(super) fn allow_windows_vst3(configuration: io::Result<Vec<u8>>) -> bool {
        match configuration {
            Ok(bytes) => serde_json::from_slice::<WindowsVst3Preference>(&bytes)
                .is_ok_and(|config| config.windows_vst3_enabled.unwrap_or(true)),
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    }

    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            writes: Mutex::new(()),
            audio_version: AtomicU64::new(0),
            presets_version: AtomicU64::new(0),
            effect_rack_limit: AtomicU32::new(DEFAULT_RACK_LIMIT),
            hidden_windows_vst3_kinds: RwLock::new(Vec::new()),
        }
    }

    pub(crate) async fn load_preferences(&self) {
        if let Ok(config) = self.read::<Configuration>(CONFIG_FILE).await {
            self.effect_rack_limit.store(config.effect_rack_limit(), Ordering::Relaxed);
            self.update_windows_vst3_visibility(&config).await;
        }
    }

    pub(super) async fn update_windows_vst3_visibility(&self, config: &Configuration) {
        let hidden = if config.windows_vst3_enabled == Some(false) {
            config.windows_vst3_kinds.clone()
        } else {
            Vec::new()
        };
        *self.hidden_windows_vst3_kinds.write().await = hidden;
    }

    pub async fn version(&self) -> JsonValue {
        let runtime = fs::metadata(self.directory.join(super::RUNTIME_FILE))
            .await
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .map(|time| {
                DateTime::<Utc>::from(time).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
            })
            .unwrap_or_else(|| MISSING_RUNTIME_TIMESTAMP.to_owned());
        json!({"audio": self.audio_version.load(Ordering::Relaxed),
            "effectRackLimit": self.effect_rack_limit.load(Ordering::Relaxed),
            "presets": self.presets_version.load(Ordering::Relaxed), "runtime": runtime,
            "hiddenWindowsVst3Kinds": *self.hidden_windows_vst3_kinds.read().await})
    }

    pub(super) async fn read<T: DeserializeOwned>(&self, name: &str) -> io::Result<T> {
        Ok(serde_json::from_slice(
            &fs::read(self.directory.join(name)).await?,
        )?)
    }

    pub(super) async fn runtime(&self) -> Option<Runtime> {
        self.read(super::RUNTIME_FILE).await.ok()
    }

    pub(super) async fn configuration(&self) -> io::Result<Configuration> {
        match self.read(CONFIG_FILE).await {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            result => return result,
        }
        let mut profiles = BTreeMap::new();
        match fs::read_dir(&self.directory).await {
            Ok(mut entries) => {
                while let Some(entry) = entries.next_entry().await? {
                    let name = entry.file_name();
                    let Some(name) = name
                        .to_str()
                        .and_then(|name| name.strip_prefix(LEGACY_PORT_PROFILE_PREFIX))
                        .and_then(|name| name.strip_suffix(LEGACY_PORT_PROFILE_EXTENSION))
                    else {
                        continue;
                    };
                    let mut ports = PortProfile::default();
                    let content = fs::read_to_string(entry.path()).await?;
                    for line in content.lines() {
                        let mut fields = line.splitn(LEGACY_PORT_FIELDS, ' ');
                        let map = match fields.next() {
                            Some("capture") => &mut ports.capture,
                            Some("playback") => &mut ports.playback,
                            _ => continue,
                        };
                        if let (Some(id), Some(port)) = (
                            fields.next().and_then(|value| value.parse::<u32>().ok()),
                            fields.next(),
                        ) {
                            if (FIRST_CHANNEL..=MAX_ENGINE_CHANNELS).contains(&id) {
                                if let Some(port) = serde_json::from_str::<Option<String>>(port)? {
                                    map.insert(id, port);
                                }
                            }
                        }
                    }
                    profiles.insert(name.to_owned(), ports);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(Configuration {
            device: self.read(LEGACY_AUDIO_DEVICE_FILE).await.ok(),
            port_profiles: Some(profiles),
            ..Configuration::default()
        })
    }

    pub(super) async fn write_configuration(&self, config: &Configuration) -> io::Result<()> {
        self.write_json(CONFIG_FILE, config).await
    }

    pub(super) async fn write_runtime(&self, runtime: &Runtime) -> io::Result<()> {
        self.write_json(super::RUNTIME_FILE, runtime).await
    }

    pub(super) async fn write_json(&self, name: &str, data: &impl serde::Serialize) -> io::Result<()> {
        let bytes = serde_json::to_vec(data)?;
        fs::create_dir_all(&self.directory).await?;
        let temp = self.directory.join(format!(
            "{CONFIG_TEMP_PREFIX}.{}.{CONFIG_TEMP_EXTENSION}",
            Uuid::new_v4().simple()
        ));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .await?;
        let result = async {
            file.write_all(&bytes).await?;
            file.flush().await?;
            drop(file);
            fs::rename(&temp, self.directory.join(name)).await
        }
        .await;
        if result.is_err() {
            let _ = fs::remove_file(temp).await;
        }
        result
    }
}
