mod audio;
mod deferred_vst3;
mod process;
mod vst3;
mod vst3_broker;

use super::{
    CONFIG_FILE, Configuration, Device, Runtime, Settings, presets,
    vst3::WINDOWS_VST3_DIRECTORY_ENV,
};
use crate::engine::Engine;
use audio::Session;
use rustix::fs::{FlockOperation, flock};
use std::{
    env,
    ffi::OsStr,
    fs::{File, OpenOptions},
    io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{fs, process::Command, sync::oneshot, task::JoinHandle, time::MissedTickBehavior};
use vst3::Scan;

pub(super) async fn verify_uploaded_vst3(
    settings: &Settings, path: &Path, windows: bool,
) -> io::Result<(PathBuf, Vec<(u32, String)>)> {
    let options = Options::from_env(PathBuf::new())?
        .ok_or_else(|| io::Error::other("The audio supervisor is unavailable."))?;
    if options.worker.is_none() {
        return Err(io::Error::other("The VST3 scanner is unavailable."));
    }
    let config = settings.configuration().await?;
    let scan = Scan::from_configuration(&config, &options, &settings.directory);
    let directory = if windows {
        if !scan.windows_enabled || rustix::param::page_size() != vst3::WINDOWS_PAGE_SIZE {
            return Err(io::Error::other("Enable Windows VST3 on a supported Pi first."));
        }
        options.windows_directory.clone().expect("configured Windows scan")
    } else {
        if config.vst3.is_none() && options.bundle.is_some() {
            return Err(io::Error::other("Choose a VST3 folder in Settings first."));
        }
        PathBuf::from(scan.folder())
    };
    let names = vst3::scan_upload(settings, &options, path, windows).await?;
    Ok((directory, names))
}

pub(super) async fn installed_vst3_bundles(settings: &Settings) -> io::Result<Vec<(bool, PathBuf)>> {
    let Some(options) = Options::from_env(PathBuf::new())? else { return Ok(Vec::new()) };
    let config = settings.configuration().await?;
    let scan = Scan::from_configuration(&config, &options, &settings.directory);
    let native = (!(config.vst3.is_none() && options.bundle.is_some()))
        .then(|| PathBuf::from(scan.folder()));
    let mut bundles = Vec::new();
    for (windows, directory) in [(false, native), (true, options.windows_directory)] {
        let Some(directory) = directory else { continue };
        let Ok(root) = fs::canonicalize(directory).await else { continue };
        if root.parent().is_none() { continue; }
        let deadline = tokio::time::Instant::now() + vst3::NATIVE_SCAN_BUDGET;
        bundles.extend(vst3::bundle_paths(root, deadline).await.into_iter().map(|path| (windows, path)));
    }
    Ok(bundles)
}

const ENGINE_ENV: &str = "KLANGKERN_AUDIO_ENGINE";
const SERVER_ENV: &str = "KLANGKERN_JACK_SERVER";
const DEFAULT_SERVER: &str = "klangkern-live";
const VST3_WORKER_ENV: &str = "KLANGKERN_VST3_WORKER";
const VST3_DIRECTORY_ENV: &str = "KLANGKERN_VST3_DIRECTORY";
const VST3_BUNDLE_ENV: &str = "KLANGKERN_VST3_BUNDLE";
const VST3_SCRIPTS_ENV: &str = "KLANGKERN_VST3_SCRIPTS";
const DEFAULT_SCRIPTS: &str = "scripts";
const LOCK_FILE: &str = "audio-launcher.lock";
const LEGACY_AUDIO_DEVICE_FILE: &str = "audio-device.json";
const LEGACY_LAST_GOOD_FILE: &str = "audio-last-good.json";
const POLL_INTERVAL: Duration = Duration::from_millis(250);

pub(super) fn windows_scan_budget() -> Duration {
    if std::env::var_os(ENGINE_ENV).is_some()
        && std::env::var_os(WINDOWS_VST3_DIRECTORY_ENV).is_some()
        && rustix::param::page_size() == vst3::WINDOWS_PAGE_SIZE
    {
        vst3::WINDOWS_SCAN_BUDGET + vst3::NATIVE_SCAN_BUDGET
    } else {
        Duration::ZERO
    }
}

struct Options {
    engine: PathBuf,
    socket: PathBuf,
    server: String,
    worker: Option<PathBuf>,
    directory: Option<PathBuf>,
    bundle: Option<PathBuf>,
    scripts: PathBuf,
    windows_directory: Option<PathBuf>,
}

impl Options {
    fn from_env(socket: PathBuf) -> io::Result<Option<Self>> {
        let Some(engine) = env::var_os(ENGINE_ENV) else {
            return Ok(None);
        };
        let cwd = env::current_dir()?;
        let path = |name| env::var_os(name).map(|value| cwd.join(value));
        let worker = path(VST3_WORKER_ENV);
        let directory = path(VST3_DIRECTORY_ENV);
        let bundle = path(VST3_BUNDLE_ENV);
        let windows_directory = super::vst3::windows_vst3_configured()
            .then(|| path(WINDOWS_VST3_DIRECTORY_ENV))
            .flatten();
        if directory.is_some() && bundle.is_some() {
            return Err(io::Error::other(
                "Choose a VST3 directory or a single VST3 bundle",
            ));
        }
        if worker.is_none()
            && (directory.is_some() || bundle.is_some() || windows_directory.is_some())
        {
            return Err(io::Error::other(
                "VST3 discovery requires KLANGKERN_VST3_WORKER",
            ));
        }
        Ok(Some(Self {
            engine: cwd.join(engine),
            socket,
            server: env::var(SERVER_ENV).unwrap_or_else(|_| DEFAULT_SERVER.into()),
            worker,
            directory,
            bundle,
            scripts: path(VST3_SCRIPTS_ENV).unwrap_or_else(|| cwd.join(DEFAULT_SCRIPTS)),
            windows_directory,
        }))
    }

    fn jack_command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env("JACK_DEFAULT_SERVER", &self.server)
            .env("JACK_NO_START_SERVER", "1")
            .kill_on_drop(true);
        command
    }
}

pub(crate) struct AudioSupervisor {
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<()>,
}

impl AudioSupervisor {
    pub(crate) async fn start(
        settings: Arc<Settings>,
        socket: PathBuf,
    ) -> io::Result<Option<Self>> {
        let Some(options) = Options::from_env(socket)? else {
            return Ok(None);
        };
        let mut directories = std::fs::DirBuilder::new();
        use std::os::unix::fs::DirBuilderExt;
        directories
            .recursive(true)
            .mode(0o700)
            .create(&settings.directory)?;
        let lock = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(settings.directory.join(LOCK_FILE))?;
        flock(&lock, FlockOperation::NonBlockingLockExclusive)
            .map_err(|error| io::Error::new(io::ErrorKind::AlreadyExists, error))?;
        if audio::jack_ready(&options).await || audio::engine_ready(&options.socket) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "The JACK server or engine socket is already in use",
            ));
        }
        let (shutdown, stop) = oneshot::channel();
        let task = tokio::spawn(async move {
            if let Err(error) = supervise(settings, options, lock, stop).await {
                eprintln!("Audio supervisor stopped: {error}");
            }
        });
        Ok(Some(Self { shutdown, task }))
    }

    pub(crate) async fn shutdown(self) {
        let _ = self.shutdown.send(());
        let _ = self.task.await;
    }
}

struct Active {
    device: Device,
    scan: Scan,
    session: Session,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

async fn stamp(path: &Path) -> Option<Stamp> {
    let data = fs::metadata(path).await.ok()?;
    Some(Stamp {
        device: data.dev(),
        inode: data.ino(),
        length: data.len(),
        modified: (data.mtime(), data.mtime_nsec()),
        changed: (data.ctime(), data.ctime_nsec()),
    })
}

async fn supervise(
    settings: Arc<Settings>,
    options: Options,
    _lock: File,
    mut stop: oneshot::Receiver<()>,
) -> io::Result<()> {
    let mut last_good = settings
        .runtime()
        .await
        .and_then(|runtime| runtime.last_good)
        .filter(audio::valid_device);
    if last_good.is_none() {
        last_good = settings
            .read(LEGACY_LAST_GOOD_FILE)
            .await
            .ok()
            .filter(audio::valid_device);
    }
    publish(&settings, None, last_good.clone(), None).await?;
    let mut active: Option<Active> = None;
    let mut attempted = None;
    let mut current_config = None;
    let mut observed = None;
    let engine = Engine(options.socket.clone());
    let configuration_path = settings.directory.join(CONFIG_FILE);
    let legacy_device_path = settings.directory.join(LEGACY_AUDIO_DEVICE_FILE);
    let mut interval = tokio::time::interval(POLL_INTERVAL);
    interval.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let outcome = async {
        loop {
            tokio::select! {
                biased;
                _ = &mut stop => return Ok(()),
                _ = interval.tick() => {}
            }
            if active
                .as_mut()
                .is_some_and(|active| active.session.stopped())
            {
                stop_audio(&mut active).await;
                publish(
                    &settings,
                    None,
                    last_good.clone(),
                    Some("The audio process stopped. Select a device to start it again.".into()),
                )
                .await?;
            }
            let current = tokio::join!(stamp(&configuration_path), stamp(&legacy_device_path));
            if observed != Some(current) {
                match settings.configuration().await {
                    Ok(config) => {
                        observed = Some(current);
                        current_config = Some(config);
                    }
                    Err(_) => continue,
                }
            }
            let Some(config) = &current_config else {
                continue;
            };
            let Some(device) = config
                .device
                .as_ref()
                .filter(|device| audio::valid_device(device))
            else {
                continue;
            };
            let scan = Scan::from_configuration(config, &options, &settings.directory);
            let selection = (device.clone(), scan.clone());
            if attempted.as_ref() == Some(&selection) {
                continue;
            }
            attempted = Some(selection);
            if active.as_ref().is_some_and(|current| {
                current.device.same_audio(Some(device)) && current.scan == scan
            }) {
                publish(&settings, active.as_ref(), last_good.clone(), None).await?;
                continue;
            }
            if let Some(current) = active.as_mut()
                && current.device.same_audio(Some(device))
                && current.scan.catalog_only_change(&scan)
            {
                tokio::select! {
                    biased;
                    _ = &mut stop => return Ok(()),
                    _ = current.session.refresh_vst3(&scan, &options, &settings, &engine, device.sample_rate) => {}
                }
                current.scan = scan;
                publish(&settings, active.as_ref(), last_good.clone(), None).await?;
                continue;
            }
            let previous = active
                .as_ref()
                .map(|current| (current.device.clone(), current.scan.clone()))
                .or_else(|| last_good.clone().map(|device| (device, scan.clone())));
            let mixer = if active.as_ref().is_some_and(|current| {
                current.device.same_audio(Some(device))
                    && (current.scan.windows_enabled != scan.windows_enabled
                        || current.scan.catalog_revision != scan.catalog_revision)
            }) {
                engine.status().await.as_ref().map(presets::MixerPreset::capture)
            } else {
                None
            };
            stop_audio(&mut active).await;
            publish(&settings, None, last_good.clone(), None).await?;
            match Session::start(&options, device, &scan, config, &settings.directory).await {
                Ok(session) => {
                    if let Some(mixer) = mixer.as_ref()
                        && let Some(status) = engine.status().await
                        && let Err(error) = async {
                            presets::validate(&status, Some(mixer), None)?;
                            presets::apply(&engine, &status, Some(mixer), None).await
                        }.await
                    {
                        eprintln!("Could not restore mixer controls after refreshing the VST3 catalog: {error:?}");
                    }
                    last_good = Some(device.clone());
                    active = Some(Active {
                        device: device.clone(),
                        scan,
                        session,
                    });
                    publish(&settings, active.as_ref(), last_good.clone(), None).await?;
                }
                Err(failure) => {
                    eprintln!("Could not start audio: {failure}");
                    if let Some((device_before, mut scan_before)) = previous {
                        scan_before.windows_enabled = scan.windows_enabled;
                        if !device_before.same_audio(Some(device)) || scan_before != scan {
                            if let Ok(session) = Session::start(
                                &options,
                                &device_before,
                                &scan_before,
                                config,
                                &settings.directory,
                            )
                            .await
                            {
                                active = Some(Active {
                                    device: device_before,
                                    scan: scan_before,
                                    session,
                                });
                            }
                        }
                    }
                    publish(
                        &settings,
                        active.as_ref(),
                        last_good.clone(),
                        Some(failure.to_string()),
                    )
                    .await?;
                }
            }
        }
    }
    .await;
    stop_audio(&mut active).await;
    let cleared = publish(&settings, None, last_good, None).await;
    outcome.and(cleared)
}

async fn stop_audio(active: &mut Option<Active>) {
    if let Some(mut current) = active.take() {
        current.session.stop().await;
    }
}

async fn publish(
    settings: &Settings,
    current: Option<&Active>,
    last_good: Option<Device>,
    error: Option<String>,
) -> io::Result<()> {
    settings
        .write_runtime(&Runtime {
            active: current.map(|active| active.device.id.clone()),
            error,
            last_good,
            vst3_directory: current.map(|active| active.scan.folder()),
            vst3_revision: current.and_then(|active| active.scan.revision),
            vst3_error: current.and_then(|active| active.session.vst3_error()),
            vst3_bundle_kinds: current
                .map(|active| active.session.vst3_bundle_kinds().clone())
                .unwrap_or_default(),
        })
        .await
}
