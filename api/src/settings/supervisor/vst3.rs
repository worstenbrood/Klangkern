use super::{
    Options,
    deferred_vst3::{DeferredWorker, WINDOWS_LEGACY_STREAM_ENV},
    process,
};
use crate::{
    engine::limits::MAX_EFFECT_PARAMETERS,
    settings::{Configuration, DEFAULT_VST3_DIRECTORY, Settings, vst3::WINDOWS_VST3_NAME_SUFFIX},
};
use prost::Message as _;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    fs,
    io::AsyncReadExt as _,
    process::Command,
    time::{Instant, sleep, timeout},
};
use uuid::Uuid;

#[allow(dead_code)] // The shared schema also defines commands for the worker's JACK diagnostics.
mod wire {
    include!(concat!(env!("OUT_DIR"), "/klangkern.vst3worker.rs"));
}

const PLUGINS_PER_PLATFORM: u32 = 8;
const INSTANCES: usize = 8;
const BUNDLE_LIMIT: usize = 32;
const CATALOG_LIMIT: usize = 128 * 1024;
pub(super) const NATIVE_SCAN_BUDGET: Duration = Duration::from_secs(12);
const NATIVE_SCAN_TIMEOUT: Duration = Duration::from_secs(3);
const WINDOWS_SCAN_TIMEOUT: Duration = Duration::from_secs(25);
pub(super) const WINDOWS_SCAN_BUDGET: Duration =
    WINDOWS_SCAN_TIMEOUT.saturating_mul(PLUGINS_PER_PLATFORM);
pub(super) const WINDOWS_PAGE_SIZE: usize = 4096;
const FIRST_HASHED_KIND: u32 = 4;
const CONTINUOUS_STEP: f64 = 0.001;
const MAX_LABEL_LENGTH: usize = 128;
const NATIVE_WRAPPER: &str = "probe-vst3.sh";
const WINDOWS_WRAPPER: &str = "experiments/run-windows-vst-worker.sh";
const LOG_NAME: &str = "vst3.log";

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Scan {
    source: PathBuf,
    single: bool,
    pub windows_enabled: bool,
    pub revision: Option<Uuid>,
}

impl Scan {
    pub fn from_configuration(config: &Configuration, options: &Options, directory: &Path) -> Self {
        let windows_enabled =
            options.windows_directory.is_some() && config.windows_vst3_enabled.unwrap_or(true);
        if let Some(selection) = &config.vst3 {
            let source = PathBuf::from(&selection.directory);
            if valid_directory(&source) {
                return Self {
                    source,
                    single: false,
                    windows_enabled,
                    revision: Some(selection.revision),
                };
            }
        }
        if let Some(source) = &options.bundle {
            return Self {
                source: source.clone(),
                single: true,
                windows_enabled,
                revision: None,
            };
        }
        Self {
            source: options
                .directory
                .clone()
                .unwrap_or_else(|| directory.join(DEFAULT_VST3_DIRECTORY)),
            single: false,
            windows_enabled,
            revision: None,
        }
    }

    pub fn folder(&self) -> String {
        let path = if self.single {
            self.source.parent().unwrap_or(&self.source)
        } else {
            &self.source
        };
        path.to_string_lossy().into_owned()
    }
}

fn valid_directory(path: &Path) -> bool {
    path.is_absolute()
        && path.parent().is_some()
        && !path
            .to_string_lossy()
            .chars()
            .any(|character| character.is_control())
}

#[derive(Default)]
pub(super) struct Workers {
    deferred: Vec<DeferredWorker>,
    kinds: HashSet<u32>,
    catalog: String,
    pipes: String,
    pub error: Option<String>,
}

impl Workers {
    pub fn configure(&self, engine: &mut Command) {
        use std::os::fd::BorrowedFd;

        engine
            .env("KLANGKERN_VST3_CATALOG", &self.catalog)
            .env("KLANGKERN_VST3_WORKERS", &self.pipes);
        let fds: Vec<_> = self
            .deferred
            .iter()
            .filter_map(|worker| worker.engine_pipes.as_ref())
            .flat_map(|pipes| pipes.iter().map(AsRawFd::as_raw_fd))
            .collect();
        // The parent holds these pipes through spawn. Only the engine child clears CLOEXEC.
        unsafe {
            engine.pre_exec(move || {
                for &fd in &fds {
                    rustix::io::fcntl_setfd(
                        BorrowedFd::borrow_raw(fd),
                        rustix::io::FdFlags::empty(),
                    )?;
                }
                Ok(())
            });
        }
    }

    pub fn close_pipes(&mut self) {
        for worker in &mut self.deferred {
            worker.engine_pipes.take();
        }
    }

    pub async fn stop(&mut self) {
        self.close_pipes();
        for worker in self.deferred.drain(..) {
            let _ = worker.task.await;
        }
    }

    pub async fn start(scan: &Scan, options: &Options, directory: &Path, rate: u32) -> Self {
        let mut workers = Self::default();
        let Some(native) = &options.worker else {
            workers.error = Some("The launcher has no VST3 worker configured.".into());
            return workers;
        };
        let log = directory.join(LOG_NAME);
        let native_spec = Group {
            script: options.scripts.join(NATIVE_WRAPPER),
            executable: Some(native.clone()),
            limit: PLUGINS_PER_PLATFORM as usize,
            budget: NATIVE_SCAN_BUDGET,
            command_timeout: NATIVE_SCAN_TIMEOUT,
        };
        workers
            .scan_group(native_spec, &scan.source, scan.single, &log, rate, None)
            .await;
        if scan.windows_enabled && let Some(windows) = &options.windows_directory {
            if rustix::param::page_size() == WINDOWS_PAGE_SIZE {
                let settings = Settings::new(directory.to_owned());
                let windows_spec = Group {
                    script: options.scripts.join(WINDOWS_WRAPPER),
                    executable: None,
                    limit: PLUGINS_PER_PLATFORM as usize,
                    budget: WINDOWS_SCAN_BUDGET,
                    command_timeout: WINDOWS_SCAN_TIMEOUT,
                };
                let mut windows_workers = Self {
                    kinds: workers.kinds.clone(),
                    ..Self::default()
                };
                windows_workers
                    .scan_group(windows_spec, windows, false, &log, rate, Some(&settings))
                    .await;
                if settings.windows_vst3_enabled().await {
                    workers.catalog.push_str(&windows_workers.catalog);
                    workers.pipes.push_str(&windows_workers.pipes);
                    workers.deferred.append(&mut windows_workers.deferred);
                } else {
                    windows_workers.stop().await;
                }
            } else {
                eprintln!("Windows VST3 scan skipped: requires a 4 KiB kernel.");
            }
        }
        if workers.deferred.is_empty() {
            workers.error =
                Some("No compatible VST3 plugins could be loaded. See vst3.log.".into());
        }
        workers
    }

    async fn scan_group(
        &mut self,
        group: Group,
        source: &Path,
        single: bool,
        log: &Path,
        rate: u32,
        windows_settings: Option<&Settings>,
    ) {
        let deadline = Instant::now() + group.budget;
        let stop_at = self.kinds.len() + group.limit;
        let paths = if single {
            vec![source.to_owned()]
        } else {
            match fs::canonicalize(source).await {
                Ok(root) if valid_directory(&root) => bundle_paths(root, deadline).await,
                _ => return,
            }
        };
        for bundle in paths {
            if self.kinds.len() >= stop_at || Instant::now() >= deadline {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let entries = scan_bundle(
                &group,
                &bundle,
                log,
                remaining.min(group.command_timeout),
                windows_settings,
            )
            .await;
            let plugins = match entries {
                Ok(plugins) => plugins,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => break,
                Err(error) => {
                    eprintln!("VST3 scan skipped {}: {error}", bundle.display());
                    continue;
                }
            };
            for plugin in plugins {
                if self.kinds.len() >= stop_at {
                    break;
                }
                let Some((id, kind, entry)) = catalog_entry(&plugin, group.executable.is_none())
                else {
                    continue;
                };
                if !self.kinds.insert(kind) {
                    continue;
                }
                self.catalog.push_str(&entry);
                self.catalog.push('\n');
                for _ in 0..INSTANCES {
                    let group = group.clone();
                    let bundle = bundle.clone();
                    let id = id.clone();
                    let log = log.to_owned();
                    let windows_config = windows_settings.map(Settings::configuration_path);
                    let retry_with_display = windows_config.is_some()
                        && std::env::var(WINDOWS_LEGACY_STREAM_ENV).as_deref() != Ok("1");
                    match DeferredWorker::new(retry_with_display, move || {
                        if let Some(path) = windows_config.as_ref()
                            && !Settings::allow_windows_vst3(std::fs::read(path))
                        {
                            return Err(io::Error::other("Windows VST3 disabled"));
                        }
                        let mut command = group.command(&bundle);
                        command
                            .args([&id, "--stream", &rate.to_string()])
                            .stdin(Stdio::piped())
                            .stdout(Stdio::piped())
                            .stderr(process::log(&log)?);
                        Ok(command)
                    }) {
                        Ok(worker) => {
                            let [input, output] =
                                worker.engine_pipes.as_ref().expect("new worker pipes");
                            self.pipes.push_str(&format!(
                                "{kind} {} {}\n",
                                input.as_raw_fd(),
                                output.as_raw_fd()
                            ));
                            self.deferred.push(worker);
                        }
                        Err(error) => eprintln!("VST3 transport skipped: {error}"),
                    }
                }
            }
        }
    }
}

async fn wait_until_windows_disabled(settings: Option<&Settings>) {
    if let Some(settings) = settings {
        while settings.windows_vst3_enabled().await {
            sleep(super::POLL_INTERVAL).await;
        }
    } else {
        std::future::pending::<()>().await;
    }
}

#[derive(Clone)]
struct Group {
    script: PathBuf,
    executable: Option<PathBuf>,
    limit: usize,
    budget: Duration,
    command_timeout: Duration,
}

impl Group {
    fn command(&self, bundle: &Path) -> Command {
        let mut command = Command::new("bash");
        command.arg(&self.script);
        if let Some(executable) = &self.executable {
            command.arg(executable);
        }
        command.arg(bundle).kill_on_drop(true);
        command
    }
}

async fn bundle_paths(root: PathBuf, deadline: Instant) -> Vec<PathBuf> {
    let mut pending = vec![root];
    let mut bundles = Vec::new();
    while let Some(folder) = pending.pop() {
        if bundles.len() >= BUNDLE_LIMIT || Instant::now() >= deadline {
            break;
        }
        let Ok(mut entries) = fs::read_dir(folder).await else {
            continue;
        };
        let mut directories = Vec::new();
        while let Ok(Some(entry)) = entries.next_entry().await {
            if Instant::now() >= deadline {
                break;
            }
            if entry.file_type().await.is_ok_and(|kind| kind.is_dir()) {
                directories.push(entry.path());
            }
        }
        directories.sort();
        pending.extend(
            directories
                .iter()
                .rev()
                .filter(|path| !is_bundle(path))
                .cloned(),
        );
        bundles.extend(
            directories
                .into_iter()
                .filter(|path| is_bundle(path))
                .take(BUNDLE_LIMIT - bundles.len()),
        );
    }
    bundles
}

fn is_bundle(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension == "vst3")
}

async fn scan_bundle(
    group: &Group,
    path: &Path,
    log: &Path,
    duration: Duration,
    windows_settings: Option<&Settings>,
) -> io::Result<Vec<wire::Plugin>> {
    let disabled = || io::Error::new(io::ErrorKind::Interrupted, "Windows VST3 disabled");
    if let Some(settings) = windows_settings
        && !settings.windows_vst3_enabled().await
    {
        return Err(disabled());
    }
    let mut child = group
        .command(path)
        .arg("--scan")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(process::log(log)?)
        .spawn()?;
    let mut bytes = Vec::new();
    let stdout = child.stdout.take().expect("piped scan stdout");
    let scan = timeout(duration, async {
        stdout
            .take((CATALOG_LIMIT + 1) as u64)
            .read_to_end(&mut bytes)
            .await?;
        if bytes.len() > CATALOG_LIMIT {
            return Err(io::Error::other("VST3 catalog exceeds its size limit"));
        }
        if !child.wait().await?.success() {
            return Err(io::Error::other("VST3 scanner failed. See vst3.log."));
        }
        decode_catalog(&bytes)
    });
    let result = tokio::select! {
        biased;
        _ = wait_until_windows_disabled(windows_settings) => Ok(Err(disabled())),
        result = scan => result,
    };
    match result {
        Ok(Ok(plugins)) => Ok(plugins),
        Ok(Err(error)) => {
            process::stop(&mut child).await;
            Err(error)
        }
        Err(_) => {
            process::stop(&mut child).await;
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "VST3 scanner timed out",
            ))
        }
    }
}

fn decode_catalog(mut bytes: &[u8]) -> io::Result<Vec<wire::Plugin>> {
    let mut plugins = Vec::new();
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Invalid VST3 catalog frame");
    while !bytes.is_empty() {
        let (header, remaining) = bytes.split_at_checked(4).ok_or_else(invalid)?;
        let size = u32::from_be_bytes(header.try_into().map_err(|_| invalid())?) as usize;
        let (message, rest) = remaining.split_at_checked(size).ok_or_else(invalid)?;
        match wire::Reply::decode(message)?.payload {
            Some(wire::reply::Payload::Plugin(plugin)) => plugins.push(plugin),
            _ => return Err(invalid()),
        }
        bytes = rest;
    }
    Ok(plugins)
}

fn quote(value: &str) -> String {
    serde_json::Value::String(
        value
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_LABEL_LENGTH)
            .collect(),
    )
    .to_string()
}

fn catalog_entry(plugin: &wire::Plugin, windows: bool) -> Option<(String, u32, String)> {
    let id = plugin.class_id.to_ascii_uppercase();
    if id.len() != 32
        || !id.bytes().all(|byte| byte.is_ascii_hexdigit())
        || plugin.parameters.len() > MAX_EFFECT_PARAMETERS
    {
        return None;
    }
    let ([input], [output]) = (plugin.inputs.as_slice(), plugin.outputs.as_slice()) else {
        return None;
    };
    if ![1, 2].contains(&input.channels) || ![1, 2].contains(&output.channels) {
        return None;
    }
    let digest = Sha256::digest(id.as_bytes());
    let kind = FIRST_HASHED_KIND
        + u32::from_be_bytes(digest[..4].try_into().ok()?) % ((1 << 31) - FIRST_HASHED_KIND);
    let name = if windows {
        let mut name: String = plugin
            .name
            .chars()
            .filter(|character| !character.is_control())
            .take(MAX_LABEL_LENGTH - WINDOWS_VST3_NAME_SUFFIX.len())
            .collect();
        name.push_str(WINDOWS_VST3_NAME_SUFFIX);
        name
    } else {
        plugin.name.clone()
    };
    let mut fields = vec![
        kind.to_string(),
        quote(&id),
        quote(&name),
        quote(&input.name),
        input.channels.to_string(),
        quote(&output.name),
        output.channels.to_string(),
        plugin.parameters.len().to_string(),
    ];
    for parameter in &plugin.parameters {
        if !(0.0..=1.0).contains(&parameter.default_normalized) || parameter.steps < 0 {
            return None;
        }
        let step = if parameter.steps == 0 {
            CONTINUOUS_STEP
        } else {
            1.0 / f64::from(parameter.steps)
        };
        let unit =
            if parameter.minimum == 0.0 && parameter.maximum == 1.0 && !parameter.unit.is_empty() {
                format!(" {}", parameter.unit)
            } else {
                String::new()
            };
        fields.extend([
            quote(&parameter.id.to_string()),
            quote(&parameter.name),
            quote(&unit),
            parameter.default_normalized.to_string(),
            step.to_string(),
            u8::from(parameter.host_bypass && parameter.steps == 1).to_string(),
        ]);
    }
    Some((id, kind, fields.join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn windows_catalog_has_eight_classes_and_eight_workers_each() {
        let directory = std::env::temp_dir().join(format!("klangkern-scan-{}", Uuid::new_v4()));
        fs::create_dir(&directory).await.unwrap();
        let script = directory.join("worker.sh");
        fs::write(
            &script,
            "if [[ $2 == --scan ]]; then exec cat \"$1/reply\"; fi\nexec cat >/dev/null\n",
        )
        .await
        .unwrap();
        for index in 1..=9 {
            let bundle = directory.join(format!("{index}.vst3"));
            fs::create_dir(&bundle).await.unwrap();
            let bus = wire::Bus {
                name: "Stereo".into(),
                channels: 2,
            };
            let reply = wire::Reply {
                payload: Some(wire::reply::Payload::Plugin(wire::Plugin {
                    class_id: format!("{index:032X}"),
                    name: format!("Effect {index}"),
                    inputs: vec![bus.clone()],
                    outputs: vec![bus],
                    parameters: vec![],
                })),
            }
            .encode_to_vec();
            let mut frame = (reply.len() as u32).to_be_bytes().to_vec();
            frame.extend(reply);
            fs::write(bundle.join("reply"), frame).await.unwrap();
        }
        let mut workers = Workers::default();
        workers
            .scan_group(
                Group {
                    script,
                    executable: None,
                    limit: PLUGINS_PER_PLATFORM as usize,
                    budget: WINDOWS_SCAN_BUDGET,
                    command_timeout: WINDOWS_SCAN_TIMEOUT,
                },
                &directory,
                false,
                &directory.join("scan.log"),
                48_000,
                None,
            )
            .await;
        let result = (
            workers.kinds.len(),
            workers.deferred.len(),
            workers.catalog.matches("(Windows)").count(),
        );
        workers.stop().await;
        fs::remove_dir_all(directory).await.unwrap();
        assert_eq!(result, (8, 64, 8));
    }

    #[tokio::test]
    async fn disabled_windows_scan_does_not_start_the_worker() {
        let directory = std::env::temp_dir().join(format!("klangkern-scan-{}", Uuid::new_v4()));
        fs::create_dir(&directory).await.unwrap();
        let settings = Settings::new(directory.clone());
        fs::write(settings.configuration_path(), br#"{"windowsVst3Enabled":false}"#)
            .await
            .unwrap();
        let log = directory.join("scan.log");
        let result = scan_bundle(
            &Group {
                script: directory.join("worker.sh"),
                executable: None,
                limit: 1,
                budget: WINDOWS_SCAN_BUDGET,
                command_timeout: WINDOWS_SCAN_TIMEOUT,
            },
            &directory.join("unused.vst3"),
            &log,
            WINDOWS_SCAN_TIMEOUT,
            Some(&settings),
        )
        .await;
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert!(!log.exists());
        fs::remove_dir_all(directory).await.unwrap();
    }
}
