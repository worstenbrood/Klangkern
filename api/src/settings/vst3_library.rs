mod package;

use super::{EFFECT_RACK_PATCHBAY, Settings, config_failure,
    supervisor::{installed_vst3_bundles, verify_uploaded_vst3}};
use crate::{App, engine::wire::Rack, problem};
use axum::{
    Json, body::to_bytes, extract::{Query, Request, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::os::unix::ffi::OsStrExt;
use std::{io, os::unix::fs::DirBuilderExt, path::{Path, PathBuf}, sync::atomic::Ordering};
use tokio::{fs, sync::Semaphore, time::{Duration, timeout}};
use uuid::Uuid;

const MAX_UPLOAD_BYTES: usize = 64 * 1024 * 1024;
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(90);
static LIBRARY_WRITES: Semaphore = Semaphore::const_new(1);
pub(super) const REMOVED_DIRECTORY: &str = ".vst3-removed";
pub(super) const UPLOAD_PREFIX: &str = ".vst3-upload-";

fn same_origin(headers: &HeaderMap) -> bool {
    let value = |name| headers.get(name).and_then(|value| value.to_str().ok());
    match (value(header::HOST), value(header::ORIGIN)) {
        (Some(host), Some(origin)) => ["http://", "https://"].iter().any(|scheme|
            origin.strip_prefix(scheme).is_some_and(|authority| authority.eq_ignore_ascii_case(host))),
        _ => false,
    }
}

#[derive(Deserialize)]
pub(crate) struct UploadName {
    name: String,
}

struct Staging(PathBuf);
impl Staging {
    fn create(directory: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(directory)?;
        let path = directory.join(format!("{UPLOAD_PREFIX}{}", Uuid::new_v4()));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}
impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_dir_all(&self.0) {
            eprintln!("VST3 upload cleanup: {error}");
        }
    }
}

pub(crate) async fn upload(
    State(app): State<App>, Query(query): Query<UploadName>, request: Request,
) -> Response {
    if !same_origin(request.headers()) { return StatusCode::FORBIDDEN.into_response(); }
    let Ok(_permit) = LIBRARY_WRITES.try_acquire() else {
        return problem(StatusCode::CONFLICT, "Another VST3 operation is in progress.");
    };
    let body = match timeout(UPLOAD_TIMEOUT, to_bytes(request.into_body(), MAX_UPLOAD_BYTES)).await {
        Ok(Ok(bytes)) if !bytes.is_empty() => bytes,
        Ok(Ok(_)) => return problem(StatusCode::BAD_REQUEST, "Choose a nonempty VST3 file or ZIP."),
        Ok(Err(_)) => return problem(StatusCode::PAYLOAD_TOO_LARGE, "The upload limit is 64 MiB."),
        Err(_) => return problem(StatusCode::REQUEST_TIMEOUT, "The upload timed out."),
    };
    let directory = app.settings.directory.clone();
    let prepared = tokio::task::spawn_blocking(move || {
        let stage = Staging::create(&directory)?;
        let (bundle, windows) = package::prepare(&stage.0, &query.name, &body)?;
        Ok::<_, io::Error>((stage, bundle, windows))
    }).await;
    let (_stage, bundle, windows) = match prepared {
        Ok(Ok(result)) => result,
        Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData =>
            return problem(StatusCode::BAD_REQUEST, &error.to_string()),
        _ => return problem(StatusCode::INTERNAL_SERVER_ERROR, "Could not prepare the upload."),
    };
    let (destination, scanned) = match verify_uploaded_vst3(&app.settings, &bundle, windows).await {
        Ok(result) => result,
        Err(error) => return problem(StatusCode::UNPROCESSABLE_ENTITY, &error.to_string()),
    };
    let _guard = app.settings.writes.lock().await;
    if fs::create_dir_all(&destination).await.is_err() { return config_failure(); }
    let installed = destination.join(bundle.file_name().expect("prepared bundle has a name"));
    match renameat_with(CWD, &bundle, CWD, &installed, RenameFlags::NOREPLACE) {
        Ok(()) => Json(json!({"names": scanned.into_iter().map(|(_, name)| name).collect::<Vec<_>>(), "windows": windows})).into_response(),
        Err(rustix::io::Errno::EXIST) =>
            problem(StatusCode::CONFLICT, "A VST3 bundle with this name is already installed."),
        Err(error) => {
            eprintln!("VST3 installation: {error}");
            problem(StatusCode::INTERNAL_SERVER_ERROR, "Could not install the scanned bundle.")
        }
    }
}

pub(crate) async fn rescan(State(app): State<App>, headers: HeaderMap) -> Response {
    if !same_origin(&headers) { return StatusCode::FORBIDDEN.into_response(); }
    let Ok(_permit) = LIBRARY_WRITES.try_acquire() else {
        return problem(StatusCode::CONFLICT, "Another VST3 operation is in progress.");
    };
    let _guard = app.settings.writes.lock().await;
    let Ok(mut config) = app.settings.configuration().await else { return config_failure() };
    config.catalog_revision = Some(Uuid::new_v4());
    if app.settings.write_configuration(&config).await.is_err() { return config_failure(); }
    app.settings.audio_version.fetch_add(1, Ordering::Relaxed);
    StatusCode::ACCEPTED.into_response()
}

struct InstalledBundle {
    id: String,
    windows: bool,
    path: PathBuf,
}

pub(super) fn bundle_id(windows: bool, path: &Path) -> String {
    let mut digest = Sha256::new();
    digest.update([u8::from(windows)]);
    digest.update(path.as_os_str().as_bytes());
    format!("{:x}", digest.finalize())
}

async fn inventory(settings: &Settings) -> io::Result<Vec<InstalledBundle>> {
    Ok(installed_vst3_bundles(settings).await?.into_iter().map(|(windows, path)| {
        InstalledBundle { id: bundle_id(windows, &path), windows, path }
    }).collect())
}

pub(crate) async fn list(State(app): State<App>) -> Response {
    let Ok(bundles) = inventory(&app.settings).await else { return config_failure() };
    Json(bundles.into_iter().map(|bundle| json!({
        "id": bundle.id,
        "name": bundle.path.file_name().unwrap_or_default().to_string_lossy(),
        "windows": bundle.windows
    })).collect::<Vec<_>>()).into_response()
}

#[derive(Deserialize)]
pub(crate) struct BundleId {
    id: String,
}

pub(crate) async fn remove(
    State(app): State<App>, Query(query): Query<BundleId>, headers: HeaderMap,
) -> Response {
    if !same_origin(&headers) { return StatusCode::FORBIDDEN.into_response(); }
    let Ok(_permit) = LIBRARY_WRITES.try_acquire() else {
        return problem(StatusCode::CONFLICT, "Another VST3 operation is in progress.");
    };
    let Ok(bundles) = inventory(&app.settings).await else { return config_failure() };
    let Some(bundle) = bundles.into_iter().find(|bundle| bundle.id == query.id) else {
        return problem(StatusCode::NOT_FOUND, "This VST3 bundle is no longer installed.");
    };
    let scanned = match verify_uploaded_vst3(&app.settings, &bundle.path, bundle.windows).await {
        Ok((_, scanned)) => scanned,
        Err(_) => return problem(StatusCode::CONFLICT, "The Pi could not verify this bundle. Check the VST3 scanner and settings."),
    };
    let _guard = app.settings.writes.lock().await;
    let Ok(config) = app.settings.configuration().await else { return config_failure() };
    let Some(status) = app.engine.status().await else {
        return problem(StatusCode::CONFLICT, "The audio engine must be online to check whether this plug-in is in use.");
    };
    let uses_bundle = |rack: &Rack| rack.slots.iter().any(|slot| scanned.iter().any(|(kind, _)| *kind == slot.kind));
    let in_use = status.effect_rack.as_ref().is_some_and(uses_bundle)
        || config.presets.iter().flat_map(|presets| presets.values())
            .filter_map(|preset| preset.effects.as_ref()?.rack.as_ref()).any(uses_bundle)
        || config.patchbays.iter().flat_map(|devices| devices.values())
            .filter_map(|patchbays| patchbays.get(EFFECT_RACK_PATCHBAY))
            .filter_map(|rack| serde_json::from_value::<Rack>(rack.clone()).ok())
            .any(|rack| uses_bundle(&rack));
    if in_use {
        return problem(StatusCode::CONFLICT, "This plug-in is used in a rack or preset. Remove it there first.");
    }
    let Ok(current) = inventory(&app.settings).await else { return config_failure() };
    if !current.iter().any(|entry| entry.id == bundle.id) {
        return problem(StatusCode::CONFLICT, "The plug-in folder changed. Reload the library.");
    }
    let archive = app.settings.directory.join(REMOVED_DIRECTORY).join(Uuid::new_v4().to_string());
    if fs::create_dir_all(&archive).await.is_err() { return config_failure(); }
    let destination = archive.join(bundle.path.file_name().expect("installed bundle has a name"));
    if let Err(error) = renameat_with(CWD, &bundle.path, CWD, &destination, RenameFlags::NOREPLACE) {
        eprintln!("VST3 removal: {error}");
        let _ = fs::remove_dir(&archive).await;
        return problem(StatusCode::INTERNAL_SERVER_ERROR, "Could not move the bundle out of the catalog.");
    }
    StatusCode::NO_CONTENT.into_response()
}
