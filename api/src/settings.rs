pub mod presets;

use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value as JsonValue, json};
use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use tokio::{fs, io::AsyncWriteExt, sync::Mutex};
use uuid::Uuid;

use crate::{
    App,
    endpoints::{ack, decode_body, route_result, update},
    engine::{
        Engine,
        wire::{ChannelUpdate, Control, Rack, channel_update::Value},
    },
    problem,
};
use presets::SavedPreset;

const RATES: [u32; 6] = [44100, 48000, 88200, 96000, 176400, 192000];
const BUFFERS: [u32; 6] = [64, 128, 256, 512, 1024, 2048];
const BITS: [u32; 3] = [0, 16, 32];
const DEFAULT_RATE: u32 = 48000;
const DEFAULT_BUFFER: u32 = 256;
const CONFIG: &str = "audio-config.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioSelection {
    id: Option<String>,
    sample_rate: Option<u32>,
    buffer_size: Option<u32>,
    bit_depth: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Device {
    id: String,
    pcm: String,
    label: String,
    capture: bool,
    playback: bool,
    revision: Option<Uuid>,
    sample_rate: u32,
    buffer_size: u32,
    bit_depth: u32,
}

impl Default for Device {
    fn default() -> Self {
        Self {
            id: String::new(),
            pcm: String::new(),
            label: String::new(),
            capture: false,
            playback: false,
            revision: None,
            sample_rate: DEFAULT_RATE,
            buffer_size: DEFAULT_BUFFER,
            bit_depth: 0,
        }
    }
}

impl Device {
    fn same_audio(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| {
            self.id == other.id
                && self.sample_rate == other.sample_rate
                && self.buffer_size == other.buffer_size
                && self.bit_depth == other.bit_depth
        })
    }

    fn set_format(&mut self, rate: u32, buffer: u32, bits: u32) -> bool {
        if !(RATES.contains(&rate) && BUFFERS.contains(&buffer) && BITS.contains(&bits)) {
            return false;
        }
        self.sample_rate = rate;
        self.buffer_size = buffer;
        self.bit_depth = bits;
        true
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Runtime {
    active: Option<String>,
    error: Option<String>,
    last_good: Option<Device>,
    vst3_directory: Option<String>,
    vst3_revision: Option<Uuid>,
    vst3_error: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
struct Vst3Configuration {
    directory: String,
    revision: Uuid,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct PortProfile {
    capture: BTreeMap<u32, String>,
    playback: BTreeMap<u32, String>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Configuration {
    device: Option<Device>,
    port_profiles: Option<BTreeMap<String, PortProfile>>,
    patchbays: Option<BTreeMap<String, BTreeMap<String, JsonValue>>>,
    presets: Option<BTreeMap<Uuid, SavedPreset>>,
    vst3: Option<Vst3Configuration>,
}

impl Configuration {
    fn patchbay(&mut self, device: &str) -> &mut BTreeMap<String, JsonValue> {
        self.patchbays
            .get_or_insert_default()
            .entry(device.to_owned())
            .or_default()
    }

    fn ports(&mut self, device: &str) -> &mut PortProfile {
        self.port_profiles
            .get_or_insert_default()
            .entry(device.to_owned())
            .or_default()
    }
}

pub struct Settings {
    directory: PathBuf,
    pub writes: Mutex<()>,
    audio_version: AtomicU64,
    presets_version: AtomicU64,
}

impl Settings {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            writes: Mutex::new(()),
            audio_version: AtomicU64::new(0),
            presets_version: AtomicU64::new(0),
        }
    }

    pub async fn version(&self) -> JsonValue {
        let runtime = fs::metadata(self.directory.join("audio-runtime.json"))
            .await
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .map(|time| {
                DateTime::<Utc>::from(time).to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
            })
            .unwrap_or_else(|| "0001-01-01T00:00:00".to_owned());
        json!({"audio": self.audio_version.load(Ordering::Relaxed),
            "presets": self.presets_version.load(Ordering::Relaxed), "runtime": runtime})
    }

    async fn read<T: DeserializeOwned>(&self, name: &str) -> io::Result<T> {
        Ok(serde_json::from_slice(
            &fs::read(self.directory.join(name)).await?,
        )?)
    }

    async fn runtime(&self) -> Option<Runtime> {
        self.read("audio-runtime.json").await.ok()
    }

    async fn configuration(&self) -> io::Result<Configuration> {
        match self.read(CONFIG).await {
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
                        .and_then(|name| name.strip_prefix("hardware-ports."))
                        .and_then(|name| name.strip_suffix(".conf"))
                    else {
                        continue;
                    };
                    let mut ports = PortProfile::default();
                    let content = fs::read_to_string(entry.path()).await?;
                    for line in content.lines() {
                        let mut fields = line.splitn(3, ' ');
                        let map = match fields.next() {
                            Some("capture") => &mut ports.capture,
                            Some("playback") => &mut ports.playback,
                            _ => continue,
                        };
                        if let (Some(id), Some(port)) = (
                            fields.next().and_then(|value| value.parse::<u32>().ok()),
                            fields.next(),
                        ) {
                            if (1..=8).contains(&id) {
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
            device: self.read("audio-device.json").await.ok(),
            port_profiles: Some(profiles),
            ..Configuration::default()
        })
    }

    async fn write_configuration(&self, config: &Configuration) -> io::Result<()> {
        let bytes = serde_json::to_vec(config)?;
        fs::create_dir_all(&self.directory).await?;
        let temp = self
            .directory
            .join(format!("audio-config.{}.tmp", Uuid::new_v4().simple()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&temp)
            .await?;
        let result = async {
            file.write_all(&bytes).await?;
            file.flush().await?;
            drop(file);
            fs::rename(&temp, self.directory.join(CONFIG)).await
        }
        .await;
        if result.is_err() {
            let _ = fs::remove_file(temp).await;
        }
        result
    }

    pub async fn save_route(&self, engine: &Engine, change: ChannelUpdate) -> Response {
        let _guard = self.writes.lock().await;
        let Ok(mut config) = self.configuration().await else {
            return config_failure();
        };
        let Some(runtime) = self.runtime().await else {
            return route_result(engine.update(change).await);
        };
        let Some(active) = runtime
            .active
            .filter(|active| config.device.as_ref().is_some_and(|dev| dev.id == *active))
        else {
            return conflict("Wait until the selected audio device is active.");
        };
        let Some(status) = engine
            .status()
            .await
            .filter(|status| status.device_profile.as_deref() == Some(&active))
        else {
            return conflict("The audio device is changing. Try again.");
        };
        let Some(channel) = status
            .channels
            .iter()
            .find(|channel| channel.id == change.channel)
        else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let control = change.control();
        let prior = match change.value.as_ref() {
            Some(Value::Selection(source)) => {
                let mut routes: BTreeMap<_, _> = status
                    .channels
                    .iter()
                    .map(|channel| (channel.id, channel.source))
                    .collect();
                routes.insert(channel.id, *source);
                config
                    .patchbay(&active)
                    .insert("mixer".into(), json!({"outputSources": routes}));
                Value::Selection(channel.source)
            }
            Some(Value::Port(port)) => {
                let ports = config.ports(&active);
                let (map, prior) = if control == Control::CapturePort {
                    (&mut ports.capture, &channel.capture_port)
                } else {
                    (&mut ports.playback, &channel.playback_port)
                };
                map.insert(channel.id, port.clone());
                Value::Port(prior.clone().unwrap_or_default())
            }
            _ => return StatusCode::BAD_REQUEST.into_response(),
        };
        let reply = engine.update(change).await;
        if ack(&reply).is_some() && self.write_configuration(&config).await.is_err() {
            engine.update(update(channel.id, control, prior)).await;
            return unavailable("Could not save the route on the Pi.");
        }
        route_result(reply)
    }

    pub async fn save_rack(&self, engine: &Engine, rack: Rack) -> Response {
        let _guard = self.writes.lock().await;
        let Ok(mut config) = self.configuration().await else {
            return config_failure();
        };
        let Some(runtime) = self.runtime().await else {
            return route_result(engine.rack(rack).await);
        };
        let status = engine.status().await;
        let Some(active) = runtime
            .active
            .filter(|active| config.device.as_ref().is_some_and(|dev| dev.id == *active))
        else {
            return conflict("Wait until the selected audio device is active.");
        };
        let Some(status) =
            status.filter(|status| status.device_profile.as_deref() == Some(&active))
        else {
            return conflict("Wait until the selected audio device is active.");
        };
        let Some(mut prior) = status.effect_rack else {
            return conflict("This engine does not support the effects rack.");
        };
        let reply = engine.rack(rack.clone()).await;
        if let Some(revision) = ack(&reply).and_then(|ack| ack.revision) {
            store_rack(&mut config, &active, &rack);
            if self.write_configuration(&config).await.is_err() {
                prior.revision = revision;
                engine.rack(prior).await;
                return unavailable("Could not save the effects rack on the Pi.");
            }
        }
        route_result(reply)
    }
}

fn store_rack(config: &mut Configuration, device: &str, rack: &Rack) {
    config.patchbay(device).insert(
        "effectRack".into(),
        json!({"slots": rack.slots, "routes": rack.routes}),
    );
}

async fn discover_devices() -> Vec<Device> {
    let root = Path::new("/proc/asound");
    let Ok(pcm) = fs::read_to_string(root.join("pcm")).await else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    for line in pcm.lines() {
        let Some((address, description)) = line.split_once(':') else {
            continue;
        };
        let Some((card, index)) = address.split_once('-') else {
            continue;
        };
        let (Ok(card), Ok(index)) = (card.parse::<u32>(), index.parse::<u32>()) else {
            continue;
        };
        let Ok(card_id) = fs::read_to_string(root.join(format!("card{card}/id"))).await else {
            break;
        };
        let card_id = card_id.trim();
        if card_id.is_empty()
            || !card_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            continue;
        }
        let capture = line.contains(": capture ");
        let playback = line.contains(": playback ");
        if capture || playback {
            devices.push(Device {
                id: format!("{card_id}-{index}"),
                pcm: format!("hw:{card_id},{index}"),
                label: description
                    .split(':')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                capture,
                playback,
                ..Device::default()
            });
        }
    }
    devices
}

pub async fn get_audio(State(app): State<App>) -> Response {
    let Ok(config) = app.settings.configuration().await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let runtime = app.settings.runtime().await;
    let device = config.device.as_ref();
    let folder = config
        .vst3
        .map(|value| value.directory)
        .or_else(|| runtime.as_ref()?.vst3_directory.clone())
        .unwrap_or_else(|| {
            app.settings
                .directory
                .join("vst3")
                .to_string_lossy()
                .into_owned()
        });
    Json(
        json!({"devices": discover_devices().await, "selected": device.map(|device| &device.id),
        "sampleRate": device.map_or(DEFAULT_RATE, |device| device.sample_rate),
        "bufferSize": device.map_or(DEFAULT_BUFFER, |device| device.buffer_size),
        "bitDepth": device.map_or(0, |device| device.bit_depth),
        "options": {"sampleRates": RATES, "bufferSizes": BUFFERS, "bitDepths": BITS},
        "vst3Directory": folder, "runtime": runtime}),
    )
    .into_response()
}

pub async fn save_audio(
    State(app): State<App>,
    body: Result<Json<JsonValue>, JsonRejection>,
) -> Response {
    let selection: AudioSelection = match decode_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(mut device) = discover_devices()
        .await
        .into_iter()
        .find(|device| Some(&device.id) == selection.id.as_ref())
    else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let settings = &app.settings;
    let _guard = settings.writes.lock().await;
    let failure = || unavailable("Could not save the audio device.");
    let Ok(mut config) = settings.configuration().await else {
        return failure();
    };
    let previous = config.device.unwrap_or_default();
    if !device.set_format(
        selection.sample_rate.unwrap_or(previous.sample_rate),
        selection.buffer_size.unwrap_or(previous.buffer_size),
        selection.bit_depth.unwrap_or(previous.bit_depth),
    ) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    device.revision = Some(Uuid::new_v4());
    let response = json!({"selected": device.id, "sampleRate": device.sample_rate,
        "bufferSize": device.buffer_size, "bitDepth": device.bit_depth});
    config.device = Some(device);
    if settings.write_configuration(&config).await.is_err() {
        return failure();
    }
    settings.audio_version.fetch_add(1, Ordering::Relaxed);
    Json(response).into_response()
}

#[derive(Deserialize)]
pub struct Vst3Folder {
    directory: Option<String>,
}

pub async fn save_vst3(
    State(app): State<App>,
    body: Result<Json<JsonValue>, JsonRejection>,
) -> Response {
    let selection: Vst3Folder = match decode_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let invalid = || {
        problem(
            StatusCode::BAD_REQUEST,
            "Enter an existing absolute folder path on the Pi.",
        )
    };
    let Some(path) = selection
        .directory
        .filter(|path| !path.trim().is_empty() && !path.chars().any(char::is_control))
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    else {
        return invalid();
    };
    if !fs::metadata(&path)
        .await
        .is_ok_and(|metadata| metadata.is_dir())
    {
        return invalid();
    }
    // Normalize dot segments while preserving the operator's configured symlink path.
    let mut normalized = PathBuf::new();
    for segment in path.components() {
        if segment == std::path::Component::ParentDir {
            normalized.pop();
        } else {
            normalized.push(segment);
        }
    }
    if normalized.parent().is_none() {
        return problem(StatusCode::BAD_REQUEST, "Choose a dedicated VST3 folder.");
    }
    let folder = normalized.to_string_lossy().into_owned();
    let settings = &app.settings;
    let engine = &app.engine;
    let _guard = settings.writes.lock().await;
    let failure = || unavailable("Could not save the VST3 folder.");
    let Ok(mut config) = settings.configuration().await else {
        return failure();
    };
    let runtime = settings.runtime().await;
    let before = match (&config.device, runtime.as_ref()) {
        (Some(device), Some(runtime))
            if runtime.active.as_ref() == Some(&device.id)
                && device.same_audio(runtime.last_good.as_ref()) =>
        {
            engine.status().await
        }
        _ => None,
    };
    let revision = Uuid::new_v4();
    config.vst3 = Some(Vst3Configuration {
        directory: folder.clone(),
        revision,
    });
    if settings.write_configuration(&config).await.is_err() {
        return failure();
    }
    settings.audio_version.fetch_add(1, Ordering::Relaxed);
    let response =
        |detail: &str| Json(json!({"vst3Directory": folder, "detail": detail})).into_response();
    let (Some(device), Some(before)) = (config.device, before) else {
        return response("Saved. The launcher will scan this folder when audio starts.");
    };
    if before.device_profile.as_ref() != Some(&device.id) {
        return response("Saved. The launcher will scan this folder when audio starts.");
    }
    let restored = async {
        let current = settings
            .wait_for_audio(engine, &device, false, Some(revision))
            .await?;
        let mixer = presets::MixerPreset::capture(&before);
        presets::validate(&current, Some(&mixer), None)?;
        presets::apply(engine, &current, Some(&mixer), None).await
    }
    .await;
    if restored.is_err() {
        return response("Folder saved. Check audio status before unmuting.");
    }
    let error = settings
        .runtime()
        .await
        .and_then(|runtime| runtime.vst3_error);
    response(
        error
            .as_deref()
            .unwrap_or("Scan finished. Outputs are muted."),
    )
}

fn unavailable(detail: &str) -> Response {
    problem(StatusCode::SERVICE_UNAVAILABLE, detail)
}
fn conflict(detail: &str) -> Response {
    problem(StatusCode::CONFLICT, detail)
}
fn config_failure() -> Response {
    unavailable("Could not read the audio configuration.")
}
