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

pub(super) const WINDOWS_VST3_DIRECTORY_ENV: &str = "KLANGKERN_WINDOWS_VST_DIRECTORY";
pub(super) const WINDOWS_VST3_NAME_SUFFIX: &str = " (Windows)";

pub(super) fn windows_vst3_configured() -> bool {
    std::env::var_os(WINDOWS_VST3_DIRECTORY_ENV).is_some_and(|path| !path.is_empty())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum WindowsBackend {
    Box64,
    FexArm64ec,
}

const BACKEND_ENV: &str = "KLANGKERN_WINDOWS_VST_BACKEND";
const FEX_WINE_ENV: &str = "KLANGKERN_WINDOWS_VST_FEX_WINE";
const FEX_STATE_ENV: &str = "KLANGKERN_WINDOWS_VST_FEX_STATE_ROOT";

impl WindowsBackend {
    pub(crate) fn default_runtime() -> Self {
        if std::env::var(BACKEND_ENV).as_deref() == Ok("fex-arm64ec") {
            Self::FexArm64ec
        } else {
            Self::Box64
        }
    }

    pub(super) fn available() -> Vec<Self> {
        if !windows_vst3_configured() {
            return Vec::new();
        }
        let default = Self::default_runtime();
        let mut available = vec![default];
        if default == Self::Box64
            && std::env::var_os(FEX_WINE_ENV).is_some_and(|path| {
                let root = PathBuf::from(path);
                root.join("bin/wine").is_file() && root.join("bin/wineserver").is_file()
            })
            && std::env::var_os(FEX_STATE_ENV).is_some_and(|path| {
                let root = PathBuf::from(path);
                ["scan", "stream", "editor"].iter()
                    .all(|role| root.join(role).join("1/prefix/system.reg").is_file())
            })
        {
            available.push(Self::FexArm64ec);
        }
        available
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn apply(self, command: &mut tokio::process::Command) {
        if self == Self::FexArm64ec && self != Self::default_runtime() {
            command.env(BACKEND_ENV, "fex-arm64ec");
            if let Some(wine) = std::env::var_os(FEX_WINE_ENV) {
                command.env("KLANGKERN_WINDOWS_VST_WINE", wine);
            }
            if let Some(state) = std::env::var_os(FEX_STATE_ENV) {
                command.env("KLANGKERN_WINDOWS_VST_STATE_ROOT", state);
            }
            command.env_remove("KLANGKERN_WINDOWS_VST_STATE");
        }
    }
}

#[derive(serde::Deserialize)]
struct WindowsVst3Setting {
    enabled: bool,
    backend: Option<WindowsBackend>,
}

pub async fn save_windows_vst3(
    State(app): State<App>,
    body: Result<Json<JsonValue>, JsonRejection>,
) -> Response {
    let change: WindowsVst3Setting = match decode_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    if change.enabled && !windows_vst3_configured() {
        return problem(StatusCode::CONFLICT, "The Windows VST3 runtime is not configured.");
    }
    let settings = &app.settings;
    let _guard = settings.writes.lock().await;
    let Ok(mut config) = settings.configuration().await else {
        return super::config_failure();
    };
    if let Some(backend) = change.backend
        && !WindowsBackend::available().contains(&backend)
    {
        return problem(StatusCode::CONFLICT, "The selected Windows VST3 runtime is not ready.");
    }
    let backend = change.backend.or(config.windows_vst3_backend);
    if config.windows_vst3_enabled != Some(change.enabled) || config.windows_vst3_backend != backend {
        if !change.enabled && let Some(status) = app.engine.status().await {
            config.windows_vst3_kinds.extend(
                status
                    .effect_plugins
                    .iter()
                    .filter(|plugin| {
                        plugin.format == "vst3" && plugin.name.ends_with(WINDOWS_VST3_NAME_SUFFIX)
                    })
                    .map(|plugin| plugin.kind),
            );
            config.windows_vst3_kinds.sort_unstable();
            config.windows_vst3_kinds.dedup();
        }
        config.windows_vst3_enabled = Some(change.enabled);
        config.windows_vst3_backend = backend;
        if settings.write_configuration(&config).await.is_err() {
            return super::config_failure();
        }
        settings.update_windows_vst3_visibility(&config).await;
        settings.audio_version.fetch_add(1, Ordering::Relaxed);
    }
    Json(json!({"windowsVst3Enabled": change.enabled, "windowsVst3Backend": config.windows_backend()})).into_response()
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
