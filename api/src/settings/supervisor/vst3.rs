use super::{
    Options,
    deferred_vst3::{Launch, WINDOWS_LEGACY_STREAM_ENV},
    process,
    vst3_broker::{Broker, WORKER_SOCKET_ENV},
};
use crate::{
    engine::{Engine, limits::MAX_EFFECT_PARAMETERS, wire as control},
    settings::{
        Configuration, DEFAULT_VST3_DIRECTORY, Settings, vst3::WINDOWS_VST3_NAME_SUFFIX,
        vst3_library::bundle_id,
    },
};
use crate::editor_preview::catalog::{self, CatalogEntry};
use prost::Message as _;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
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

const NATIVE_PLUGIN_LIMIT: usize = 8;
const WINDOWS_PLUGIN_LIMIT: u32 = 16;
const BUNDLE_LIMIT: usize = 32;
const CATALOG_LIMIT: usize = 128 * 1024;
pub(super) const NATIVE_SCAN_BUDGET: Duration = Duration::from_secs(12);
const NATIVE_SCAN_TIMEOUT: Duration = Duration::from_secs(3);
const WINDOWS_SCAN_TIMEOUT: Duration = Duration::from_secs(25);
const WINDOWS_HEADLESS_SCAN_TIMEOUT: Duration = Duration::from_secs(8);
const WINDOWS_HEADLESS_SCAN_ENV: &str = "KLANGKERN_WINDOWS_VST_HEADLESS_SCAN";
pub(super) const WINDOWS_SCAN_BUDGET: Duration =
    WINDOWS_SCAN_TIMEOUT.saturating_mul(WINDOWS_PLUGIN_LIMIT);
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
    windows_backend: crate::settings::WindowsBackend,
    pub revision: Option<Uuid>,
    pub(super) catalog_revision: Option<Uuid>,
}

impl Scan {
    pub fn catalog_only_change(&self, next: &Self) -> bool {
        let mut current = self.clone();
        current.catalog_revision = next.catalog_revision;
        current == *next
    }

    pub fn from_configuration(config: &Configuration, options: &Options, directory: &Path) -> Self {
        let windows_enabled =
            options.windows_directory.is_some() && config.windows_vst3_enabled.unwrap_or(true);
        let windows_backend = if windows_enabled {
            config.windows_backend()
        } else {
            crate::settings::WindowsBackend::default_runtime()
        };
        if let Some(selection) = &config.vst3 {
            let source = PathBuf::from(&selection.directory);
            if valid_directory(&source) {
                return Self {
                    source,
                    single: false,
                    windows_enabled,
                    windows_backend,
                    revision: Some(selection.revision),
                    catalog_revision: config.catalog_revision,
                };
            }
        }
        if let Some(source) = &options.bundle {
            return Self {
                source: source.clone(),
                single: true,
                windows_enabled,
                windows_backend,
                revision: None,
                catalog_revision: config.catalog_revision,
            };
        }
        Self {
            source: options
                .directory
                .clone()
                .unwrap_or_else(|| directory.join(DEFAULT_VST3_DIRECTORY)),
            single: false,
            windows_enabled,
            windows_backend,
            revision: None,
            catalog_revision: config.catalog_revision,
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

pub(super) async fn scan_upload(
    settings: &Settings, options: &Options, path: &Path, windows: bool,
) -> io::Result<Vec<(u32, String)>> {
    let command_timeout = if windows { WINDOWS_SCAN_TIMEOUT } else { NATIVE_SCAN_TIMEOUT };
    let group = Group {
        script: options.scripts.join(if windows { WINDOWS_WRAPPER } else { NATIVE_WRAPPER }),
        executable: if windows { None } else { options.worker.clone() },
        limit: 1,
        budget: command_timeout,
        command_timeout,
    };
    let plugins = scan_bundle(&group, path, &settings.directory.join(LOG_NAME), command_timeout,
        windows.then_some(settings)).await?;
    let names: Vec<_> = plugins.iter()
        .filter_map(|plugin| catalog_entry(plugin, windows).map(|entry| (entry.kind, plugin.name.clone())))
        .collect();
    if names.is_empty() {
        return Err(io::Error::other("The scan found no compatible effects."));
    }
    Ok(names)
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
    launches: HashMap<u32, Launch>,
    broker: Option<Broker>,
    kinds: HashSet<u32>,
    catalog: String,
    definitions: BTreeMap<u32, control::Plugin>,
    editors: BTreeMap<u32, CatalogEntry>,
    failed_bundles: HashSet<String>,
    incomplete: bool,
    pub bundle_kinds: BTreeMap<String, Vec<u32>>,
    pub error: Option<String>,
}

impl Workers {
    pub fn configure(&self, engine: &mut Command) {
        engine
            .env("KLANGKERN_VST3_CATALOG", &self.catalog)
            .env_remove("KLANGKERN_VST3_WORKERS")
            .env_remove(WORKER_SOCKET_ENV);
        if let Some(broker) = &self.broker {
            engine.env(WORKER_SOCKET_ENV, &broker.path);
        }
    }

    pub async fn stop(&mut self) {
        if let Some(broker) = self.broker.take() {
            broker.stop().await;
        }
    }

    pub async fn refresh(
        &mut self,
        scan: &Scan,
        options: &Options,
        settings: &Settings,
        engine: &Engine,
        rate: u32,
    ) -> io::Result<()> {
        let broker = self.broker.as_ref().ok_or_else(|| io::Error::other("The VST3 broker is unavailable."))?;
        let mut next = Self::scan(scan, options, &settings.directory, rate).await;
        if next.incomplete || next.failed_bundles.iter().any(|id| self.bundle_kinds.contains_key(id)) {
            return Err(io::Error::other("The rescan was incomplete. The previous VST3 catalog is still active."));
        }

        let _guard = settings.writes.lock().await;
        let config = settings.configuration().await?;
        if Scan::from_configuration(&config, options, &settings.directory) != *scan {
            return Err(io::Error::other("VST3 settings changed during the rescan."));
        }
        let status = engine.status().await.ok_or_else(|| io::Error::other("The audio engine is unavailable."))?;
        for kind in status.effect_rack.into_iter().flat_map(|rack| rack.slots).map(|slot| slot.kind).collect::<HashSet<_>>() {
            let Some(previous) = self.definitions.get(&kind) else { continue };
            next.definitions.insert(kind, previous.clone());
            if let Some(editor) = self.editors.get(&kind) {
                next.editors.insert(kind, editor.clone());
            }
            if let Some(launch) = self.launches.get(&kind) {
                next.launches.insert(kind, launch.clone());
            }
            if let Some((id, _)) = self.bundle_kinds.iter().find(|(_, kinds)| kinds.contains(&kind)) {
                next.bundle_kinds.retain(|candidate, kinds| {
                    if candidate != id { kinds.retain(|item| *item != kind); }
                    !kinds.is_empty()
                });
                let kinds = next.bundle_kinds.entry(id.clone()).or_default();
                if !kinds.contains(&kind) { kinds.push(kind); }
            }
        }
        let plugins: Vec<_> = next.definitions.values().cloned().collect();
        broker.stage(&next.launches);
        let applied = match engine.vst3_catalog(plugins).await.and_then(|reply| reply.result) {
            Some(control::reply::Result::Ack(_)) => true,
            Some(_) => false,
            None => {
                // A lost reply can follow an applied update. Check before withdrawing launches.
                let Some(status) = engine.status().await else {
                    return Err(io::Error::other("Could not confirm the catalog update."));
                };
                status.effect_plugins.into_iter().filter(|plugin| plugin.format == "vst3")
                    .map(|plugin| (plugin.kind, plugin)).collect::<BTreeMap<_, _>>() == next.definitions
            }
        };
        if !applied {
            broker.replace(&self.launches);
            return Err(io::Error::other("The audio engine rejected the catalog update. The previous catalog is still active."));
        }
        broker.replace(&next.launches);
        next.broker = self.broker.take();
        if !next.definitions.is_empty() { next.error = None; }
        *self = next;
        self.publish_editors(settings).await;
        Ok(())
    }

    async fn publish_editors(&self, settings: &Settings) {
        let entries: Vec<_> = self.editors.values().collect();
        if let Err(error) = settings.write_json(catalog::FILE, &entries).await {
            eprintln!("Could not publish the VST3 preview catalog: {error}");
        }
    }

    pub async fn start(scan: &Scan, options: &Options, directory: &Path, rate: u32) -> Self {
        let mut workers = Self::scan(scan, options, directory, rate).await;
        if options.worker.is_some() {
            match Broker::start(workers.launches.clone()) {
                Ok(broker) => workers.broker = Some(broker),
                Err(error) => {
                    eprintln!("VST3 worker broker unavailable: {error}");
                    workers.error = Some("The VST3 worker broker could not start.".into());
                }
            }
        }
        workers.publish_editors(&Settings::new(directory.to_owned())).await;
        workers
    }

    async fn scan(scan: &Scan, options: &Options, directory: &Path, rate: u32) -> Self {
        let mut workers = Self::default();
        let Some(native) = &options.worker else {
            workers.error = Some("The launcher has no VST3 worker configured.".into());
            return workers;
        };
        let log = directory.join(LOG_NAME);
        let native_spec = Group {
            script: options.scripts.join(NATIVE_WRAPPER),
            executable: Some(native.clone()),
            limit: NATIVE_PLUGIN_LIMIT,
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
                    limit: WINDOWS_PLUGIN_LIMIT as usize,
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
                    workers.launches.extend(windows_workers.launches);
                    workers.bundle_kinds.extend(windows_workers.bundle_kinds);
                    workers.definitions.extend(windows_workers.definitions);
                    workers.editors.extend(windows_workers.editors);
                    workers.failed_bundles.extend(windows_workers.failed_bundles);
                    workers.incomplete |= windows_workers.incomplete;
                }
            } else {
                eprintln!("Windows VST3 scan skipped: requires a 4 KiB kernel.");
            }
        }
        if workers.launches.is_empty() {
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
                Err(error) if error.kind() == io::ErrorKind::NotFound => return,
                _ => {
                    self.incomplete = true;
                    return;
                }
            }
        };
        for bundle in paths {
            if self.kinds.len() >= stop_at || Instant::now() >= deadline {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            let bundle_id = bundle_id(group.executable.is_none(), &bundle);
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
                    self.failed_bundles.insert(bundle_id);
                    continue;
                }
            };
            let mut kinds = Vec::new();
            for plugin in plugins {
                if self.kinds.len() >= stop_at {
                    break;
                }
                let Some(entry) = catalog_entry(&plugin, group.executable.is_none())
                else {
                    continue;
                };
                let kind = entry.kind;
                let id = entry.id.clone();
                if !self.kinds.insert(kind) {
                    continue;
                }
                self.catalog.push_str(&catalog_line(&entry));
                self.catalog.push('\n');
                self.editors.insert(kind, CatalogEntry {
                    class_id: id.clone(),
                    title: entry.name.clone(),
                    bundle: bundle.clone(),
                    windows: group.executable.is_none(),
                });
                self.definitions.insert(kind, entry);
                kinds.push(kind);
                let group = group.clone();
                let bundle = bundle.clone();
                let log = log.to_owned();
                let windows_config = windows_settings.map(Settings::configuration_path);
                let windows_backend = match windows_settings {
                    Some(settings) => Some(settings.windows_preview_preference().await.1),
                    None => None,
                };
                let retry_with_display = windows_config.is_some()
                    && std::env::var(WINDOWS_LEGACY_STREAM_ENV).as_deref() != Ok("1");
                self.launches.insert(kind, Launch {
                    retry_windows_with_display: retry_with_display,
                    command: Arc::new(move || {
                        if let Some(path) = windows_config.as_ref()
                            && !Settings::allow_windows_vst3(std::fs::read(path))
                        {
                            return Err(io::Error::other("Windows VST3 disabled"));
                        }
                        let mut command = group.command(&bundle);
                        if let Some(backend) = windows_backend {
                            backend.apply(&mut command);
                        }
                        command
                            .args([&id, "--stream", &rate.to_string()])
                            .stdin(Stdio::piped())
                            .stdout(Stdio::piped())
                            .stderr(process::log(&log)?);
                        Ok(command)
                    }),
                });
            }
            if !kinds.is_empty() {
                self.bundle_kinds.insert(bundle_id, kinds);
            }
        }
        self.incomplete |= self.kinds.len() < stop_at && Instant::now() >= deadline;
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

pub(super) async fn bundle_paths(root: PathBuf, deadline: Instant) -> Vec<PathBuf> {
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
            let name = entry.file_name();
            if name == crate::settings::vst3_library::REMOVED_DIRECTORY
                || name.to_string_lossy().starts_with(crate::settings::vst3_library::UPLOAD_PREFIX) {
                continue;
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
    if group.executable.is_some() {
        return scan_attempt(group, path, log, duration, windows_settings, false).await;
    }

    let deadline = Instant::now() + duration;
    let headless = scan_attempt(
        group, path, log, (duration / 2).min(WINDOWS_HEADLESS_SCAN_TIMEOUT), windows_settings, true,
    ).await;
    match headless {
        Ok(plugins) if !plugins.is_empty() => return Ok(plugins),
        Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
        _ => {}
    }
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(io::Error::new(io::ErrorKind::TimedOut, "VST3 scanner timed out"));
    }
    scan_attempt(group, path, log, remaining, windows_settings, false).await
}

async fn scan_attempt(
    group: &Group,
    path: &Path,
    log: &Path,
    duration: Duration,
    windows_settings: Option<&Settings>,
    headless: bool,
) -> io::Result<Vec<wire::Plugin>> {
    let disabled = || io::Error::new(io::ErrorKind::Interrupted, "Windows VST3 disabled");
    if let Some(settings) = windows_settings
        && !settings.windows_vst3_enabled().await
    {
        return Err(disabled());
    }
    let mut command = group.command(path);
    if let Some(settings) = windows_settings {
        settings.windows_preview_preference().await.1.apply(&mut command);
    }
    if group.executable.is_none() {
        command.env(WINDOWS_HEADLESS_SCAN_ENV, if headless { "1" } else { "0" });
    }
    let mut child = command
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

fn label(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).take(MAX_LABEL_LENGTH).collect()
}

fn catalog_entry(plugin: &wire::Plugin, windows: bool) -> Option<control::Plugin> {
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
        let mut name: String = plugin.name.chars().filter(|character| !character.is_control())
            .take(MAX_LABEL_LENGTH - WINDOWS_VST3_NAME_SUFFIX.len()).collect();
        name.push_str(WINDOWS_VST3_NAME_SUFFIX);
        name
    } else {
        label(&plugin.name)
    };
    let bus = |bus: &wire::Bus| control::AudioBus { name: label(&bus.name), channels: bus.channels as u32 };
    let mut parameters = Vec::with_capacity(plugin.parameters.len());
    for parameter in &plugin.parameters {
        if !(0.0..=1.0).contains(&parameter.default_normalized) || parameter.steps < 0 {
            return None;
        }
        let step = if parameter.steps == 0 { CONTINUOUS_STEP } else { 1.0 / f64::from(parameter.steps) };
        let unit = if parameter.minimum == 0.0 && parameter.maximum == 1.0 && !parameter.unit.is_empty() {
            label(&format!(" {}", parameter.unit))
        } else {
            String::new()
        };
        let host_bypass = parameter.host_bypass && parameter.steps == 1;
        parameters.push(control::Parameter {
            id: parameter.id.to_string(),
            name: label(&parameter.name),
            r#type: if host_bypass { "boolean" } else { "float" }.into(),
            min: 0.0,
            max: 1.0,
            default_value: parameter.default_normalized as f32,
            step: step as f32,
            unit,
            host_bypass,
        });
    }
    Some(control::Plugin {
        kind, id, name, format: "vst3".into(),
        inputs: vec![bus(input)], outputs: vec![bus(output)], parameters,
    })
}

fn catalog_line(plugin: &control::Plugin) -> String {
    let quote = |value: &str| serde_json::Value::String(value.to_owned()).to_string();
    let input = &plugin.inputs[0];
    let output = &plugin.outputs[0];
    let mut fields = vec![
        plugin.kind.to_string(), quote(&plugin.id), quote(&plugin.name),
        quote(&input.name), input.channels.to_string(),
        quote(&output.name), output.channels.to_string(),
        plugin.parameters.len().to_string(),
    ];
    for parameter in &plugin.parameters {
        fields.extend([
            quote(&parameter.id), quote(&parameter.name), quote(&parameter.unit),
            parameter.default_value.to_string(), parameter.step.to_string(),
            u8::from(parameter.host_bypass).to_string(),
        ]);
    }
    fields.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn windows_catalog_registers_up_to_sixteen_classes_without_starting_workers() {
        let directory = std::env::temp_dir().join(format!("klangkern-scan-{}", Uuid::new_v4()));
        fs::create_dir(&directory).await.unwrap();
        let script = directory.join("worker.sh");
        fs::write(
            &script,
            "if [[ $2 == --scan ]]; then exec cat \"$1/reply\"; fi\nexec cat >/dev/null\n",
        )
        .await
        .unwrap();
        for index in 1..=WINDOWS_PLUGIN_LIMIT + 1 {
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
                    limit: WINDOWS_PLUGIN_LIMIT as usize,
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
            workers.launches.len(),
            workers.catalog.matches("(Windows)").count(),
        );
        assert_eq!(workers.bundle_kinds.len(), WINDOWS_PLUGIN_LIMIT as usize);
        assert_eq!(
            workers.bundle_kinds.values().flatten().copied().collect::<HashSet<_>>(),
            workers.kinds,
        );
        workers.stop().await;
        fs::remove_dir_all(directory).await.unwrap();
        assert_eq!(result, (16, 16, 16));
    }

    #[tokio::test]
    async fn windows_scan_falls_back_to_display_without_reusing_partial_output() {
        let directory = std::env::temp_dir().join(format!("klangkern-scan-{}", Uuid::new_v4()));
        fs::create_dir(&directory).await.unwrap();
        let script = directory.join("scan.sh");
        fs::write(
            &script,
            format!("#!/bin/sh\nif [ \"${{{WINDOWS_HEADLESS_SCAN_ENV}:-0}}\" = 1 ]; then\n  printf partial\n  exit 1\nfi\ncat \"$1/reply\"\n"),
        )
        .await
        .unwrap();
        let frame = wire::Reply {
            payload: Some(wire::reply::Payload::Plugin(wire::Plugin {
                name: "Display fallback".into(),
                ..Default::default()
            })),
        }
        .encode_to_vec();
        let mut bytes = (frame.len() as u32).to_be_bytes().to_vec();
        bytes.extend(frame);
        fs::write(directory.join("reply"), bytes).await.unwrap();
        let group = Group {
            script, executable: None, limit: 1, budget: WINDOWS_SCAN_TIMEOUT,
            command_timeout: WINDOWS_SCAN_TIMEOUT,
        };
        let plugins = scan_bundle(
            &group, &directory, &directory.join("scan.log"), Duration::from_secs(2), None,
        ).await.unwrap();
        fs::remove_dir_all(directory).await.unwrap();
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].name, "Display fallback");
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
