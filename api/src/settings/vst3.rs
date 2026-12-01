use super::presets;
use crate::{
    App, endpoints::decode_body, problem, settings::Vst3Configuration, settings::Vst3Folder,
    settings::unavailable,
};
use axum::{
    Json, extract::State, extract::rejection::JsonRejection, http::StatusCode,
    response::IntoResponse, response::Response,
};
use serde_json::Value as JsonValue;
use serde_json::json;
use std::{path::PathBuf, sync::atomic::Ordering};
use tokio::fs;
use uuid::Uuid;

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
