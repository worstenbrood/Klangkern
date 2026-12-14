use crate::{
    engine::limits::RACK_SLOTS,
    App, endpoints::decode_body, settings::AudioSelection, settings::BIT_DEPTHS,
    settings::BUFFER_SIZES, settings::DEFAULT_BUFFER_SIZE, settings::DEFAULT_SAMPLE_RATE,
    settings::Device, settings::SAMPLE_RATES, settings::unavailable,
};
use axum::{
    Json, extract::State, extract::rejection::JsonRejection, http::StatusCode,
    response::IntoResponse, response::Response,
};
use serde_json::Value as JsonValue;
use serde_json::json;
use std::{collections::HashMap, path::Path, sync::atomic::Ordering};
use tokio::fs;
use uuid::Uuid;

pub(super) async fn discover_devices() -> Vec<Device> {
    let root = Path::new(ALSA_ROOT);
    let Ok(pcm) = fs::read_to_string(root.join(PCM_FILE)).await else {
        return Vec::new();
    };
    let mut devices = Vec::new();
    let mut card_ids = HashMap::new();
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
        if let std::collections::hash_map::Entry::Vacant(entry) = card_ids.entry(card) {
            entry.insert(
                fs::read_to_string(root.join(format!("card{card}/id")))
                    .await
                    .ok(),
            );
        }
        let Some(card_id) = card_ids[&card].as_deref().map(str::trim) else {
            continue;
        };
        if card_id.is_empty()
            || !card_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        {
            continue;
        }
        let capture = line.contains(CAPTURE_MARKER);
        let playback = line.contains(PLAYBACK_MARKER);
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

const ALSA_ROOT: &str = "/proc/asound";
const PCM_FILE: &str = "pcm";
const CAPTURE_MARKER: &str = ": capture ";
const PLAYBACK_MARKER: &str = ": playback ";

pub async fn get_audio(State(app): State<App>) -> Response {
    let (config, runtime, devices) = tokio::join!(
        app.settings.configuration(),
        app.settings.runtime(),
        discover_devices(),
    );
    let Ok(config) = config else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let device = config.device.as_ref();
    let effect_rack_limit = config.effect_rack_limit();
    let windows_configured = super::vst3::windows_vst3_configured();
    let windows_backend = config.windows_backend();
    let folder = config
        .vst3
        .map(|value| value.directory)
        .or_else(|| runtime.as_ref()?.vst3_directory.clone())
        .unwrap_or_else(|| {
            app.settings
                .directory
                .join(super::DEFAULT_VST3_DIRECTORY)
                .to_string_lossy()
                .into_owned()
        });
    Json(
        json!({"devices": devices, "selected": device.map(|device| &device.id),
        "sampleRate": device.map_or(DEFAULT_SAMPLE_RATE, |device| device.sample_rate),
        "bufferSize": device.map_or(DEFAULT_BUFFER_SIZE, |device| device.buffer_size),
        "bitDepth": device.map_or(super::DEFAULT_BIT_DEPTH, |device| device.bit_depth),
        "options": {"sampleRates": SAMPLE_RATES, "bufferSizes": BUFFER_SIZES, "bitDepths": BIT_DEPTHS},
        "vst3Directory": folder, "runtime": runtime,
        "effectRackLimit": effect_rack_limit, "effectRackCapacity": RACK_SLOTS,
        "windowsVst3Configured": windows_configured,
        "windowsVst3Backend": windows_backend,
        "windowsVst3Backends": super::WindowsBackend::available(),
        "windowsVst3Enabled": windows_configured && config.windows_vst3_enabled.unwrap_or(true)}),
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
