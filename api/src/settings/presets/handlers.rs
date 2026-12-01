use super::{EffectsPreset, MixerPreset, PresetError, Save, SavedPreset, Sections};
use crate::{
    App, endpoints::decode_body, problem, settings::AudioSelection, settings::conflict,
    settings::unavailable,
};
use axum::{
    Json, extract::State, extract::rejection::JsonRejection, http::StatusCode,
    response::IntoResponse, response::Response,
};
use chrono::Utc;
use serde_json::Value as JsonValue;
use serde_json::json;
use std::sync::atomic::Ordering;
use uuid::Uuid;

const MAX_NAME_UTF16_UNITS: usize = 80;

pub async fn list(State(app): State<App>) -> Response {
    let Ok(config) = app.settings.configuration().await else {
        return unavailable("Could not read the presets.");
    };
    let mut presets: Vec<_> = config.presets.unwrap_or_default().into_iter().collect();
    presets.sort_by_key(|(_, preset)| std::cmp::Reverse(preset.saved_at));
    Json(
        presets
            .iter()
            .map(|(id, preset)| preset.describe(*id))
            .collect::<Vec<_>>(),
    )
    .into_response()
}

pub async fn save(
    State(app): State<App>,
    body: Result<Json<JsonValue>, JsonRejection>,
) -> Response {
    let request: Save = match decode_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let sections = request.sections;
    let Some(name) = request
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| {
            !name.is_empty()
                && name.encode_utf16().count() <= MAX_NAME_UTF16_UNITS
                && !name.chars().any(char::is_control)
        })
        .filter(|_| sections.any())
    else {
        return problem(
            StatusCode::BAD_REQUEST,
            "Enter a preset name and select at least one section.",
        );
    };
    let settings = &app.settings;
    let _guard = settings.writes.lock().await;
    let failure = || unavailable("Could not save the preset.");
    let Ok(mut config) = settings.configuration().await else {
        return failure();
    };
    let audio = if sections.audio {
        let Some(device) = config.device.as_ref() else {
            return conflict("Select an audio device before saving its settings.");
        };
        Some(AudioSelection {
            id: Some(device.id.clone()),
            sample_rate: Some(device.sample_rate),
            buffer_size: Some(device.buffer_size),
            bit_depth: Some(device.bit_depth),
        })
    } else {
        None
    };
    let status = if sections.mixer || sections.effects {
        let Some(status) = app.engine.status().await else {
            return unavailable("The audio engine must be online to save the mixer or effects.");
        };
        if let Some(device) = config.device.as_ref().filter(|_| sections.audio) {
            let runtime = settings.runtime().await;
            if status.device_profile.as_ref() != Some(&device.id)
                || runtime.is_some_and(|runtime| {
                    runtime.active.as_ref() != Some(&device.id)
                        || !device.same_audio(runtime.last_good.as_ref())
                })
            {
                return conflict("Wait until the selected audio device is active.");
            }
        }
        Some(status)
    } else {
        None
    };
    let preset = SavedPreset {
        name: name.to_owned(),
        saved_at: Utc::now(),
        audio,
        mixer: status.as_ref().filter(|_| sections.mixer).map(|status| {
            let mut mixer = MixerPreset::capture(status);
            mixer.stereo_mixer = request.stereo_mixer;
            mixer
        }),
        effects: status
            .as_ref()
            .filter(|_| sections.effects)
            .map(EffectsPreset::capture),
    };
    let id = Uuid::new_v4();
    let summary = preset.describe(id);
    config.presets.get_or_insert_default().insert(id, preset);
    if settings.write_configuration(&config).await.is_err() {
        return failure();
    }
    settings.presets_version.fetch_add(1, Ordering::Relaxed);
    (
        StatusCode::CREATED,
        [(axum::http::header::LOCATION, crate::http::PRESETS_PATH)],
        Json(summary),
    )
        .into_response()
}

pub async fn remove(
    State(app): State<App>,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Response {
    let Ok(id) = Uuid::parse_str(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let settings = &app.settings;
    let _guard = settings.writes.lock().await;
    let failure = || unavailable("Could not remove the preset.");
    let Ok(mut config) = settings.configuration().await else {
        return failure();
    };
    if config
        .presets
        .as_mut()
        .and_then(|presets| presets.remove(&id))
        .is_some()
    {
        if settings.write_configuration(&config).await.is_err() {
            return failure();
        }
        settings.presets_version.fetch_add(1, Ordering::Relaxed);
    }
    StatusCode::NO_CONTENT.into_response()
}

pub async fn load(
    State(app): State<App>,
    axum::extract::Path(id): axum::extract::Path<String>,
    body: Result<Json<JsonValue>, JsonRejection>,
) -> Response {
    let Ok(id) = Uuid::parse_str(&id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let sections: Sections = match decode_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if !sections.any() {
        return problem(
            StatusCode::BAD_REQUEST,
            "Select at least one section to load.",
        );
    }
    let settings = &app.settings;
    let _guard = settings.writes.lock().await;
    let Ok(config) = settings.configuration().await else {
        return unavailable("Could not access the preset configuration.");
    };
    let Some(preset) = config.presets.as_ref().and_then(|presets| presets.get(&id)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let audio = preset.audio.as_ref().filter(|_| sections.audio);
    let mixer = preset.mixer.clone().filter(|_| sections.mixer);
    let stereo_mixer = mixer.as_ref().and_then(|mixer| mixer.stereo_mixer);
    let effects = preset.effects.clone().filter(|_| sections.effects);
    if (sections.audio && audio.is_none())
        || (sections.mixer && mixer.is_none())
        || (sections.effects && effects.is_none())
    {
        return problem(
            StatusCode::BAD_REQUEST,
            "The preset does not contain every selected section.",
        );
    }
    match settings
        .apply_preset(&app.engine, &config, audio, mixer, effects)
        .await
    {
        Ok(()) => match stereo_mixer {
            Some(enabled) => Json(json!({"ok": true, "stereoMixer": enabled})).into_response(),
            None => Json(json!({"ok": true})).into_response(),
        },
        Err(PresetError::Conflict(detail)) => conflict(&detail),
        Err(PresetError::Storage) => unavailable("Could not save the loaded configuration."),
        Err(PresetError::Recovery) => unavailable(
            "Could not finish loading or restore the previous preset state. Verify the mixer before unmuting.",
        ),
    }
}
