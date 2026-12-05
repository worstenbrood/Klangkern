use super::{
    Configuration, Device, Options, process,
    vst3::{Scan, Workers},
};
use crate::{
    endpoints::{expand_saved_rack, valid_rack},
    engine::{
        limits::{FIRST_CHANNEL, MAX_ENGINE_CHANNELS},
        wire::Rack,
    },
    settings::{EFFECT_RACK_PATCHBAY, MIXER_PATCHBAY},
};
use std::{
    collections::BTreeMap,
    io,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    fs,
    process::{Child, Command},
    time::{Instant, sleep, timeout},
};

const START_TIMEOUT: Duration = Duration::from_secs(5);
const READY_POLL_INTERVAL: Duration = Duration::from_millis(250);
const PERIOD_COUNT: &str = "3";
const ALSA_ROOT: &str = "/proc/asound";

pub(super) fn valid_device(device: &Device) -> bool {
    let Some((card, pcm)) = device
        .pcm
        .strip_prefix("hw:")
        .and_then(|pcm| pcm.split_once(','))
    else {
        return false;
    };
    !card.is_empty()
        && card
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !pcm.is_empty()
        && pcm.bytes().all(|byte| byte.is_ascii_digit())
        && device.id == format!("{card}-{pcm}")
        && (device.capture || device.playback)
        && crate::settings::SAMPLE_RATES.contains(&device.sample_rate)
        && crate::settings::BUFFER_SIZES.contains(&device.buffer_size)
        && crate::settings::BIT_DEPTHS.contains(&device.bit_depth)
}

pub(super) struct Session {
    jack: Child,
    engine: Option<Child>,
    workers: Workers,
}

impl Session {
    pub fn vst3_error(&self) -> Option<String> {
        self.workers.error.clone()
    }

    pub fn vst3_bundle_kinds(&self) -> &BTreeMap<String, Vec<u32>> {
        &self.workers.bundle_kinds
    }

    pub async fn refresh_vst3(
        &mut self,
        scan: &Scan,
        options: &Options,
        settings: &crate::Settings,
        engine: &crate::engine::Engine,
        rate: u32,
    ) {
        if let Err(error) = self.workers.refresh(scan, options, settings, engine, rate).await {
            eprintln!("VST3 rescan: {error}");
            self.workers.error = Some(error.to_string());
        }
    }

    pub fn stopped(&mut self) -> bool {
        self.jack.try_wait().ok() != Some(None)
            || self
                .engine
                .as_mut()
                .is_none_or(|engine| engine.try_wait().ok() != Some(None))
    }

    pub async fn stop(&mut self) {
        if let Some(engine) = self.engine.as_mut() {
            process::stop(engine).await;
        }
        self.workers.stop().await;
        process::stop(&mut self.jack).await;
    }

    pub async fn start(
        options: &Options,
        device: &Device,
        scan: &Scan,
        config: &Configuration,
        directory: &Path,
    ) -> io::Result<Self> {
        let mode = match (device.capture, device.playback) {
            (true, true) => "-d",
            (true, false) => "-C",
            (false, true) => "-P",
            (false, false) => {
                return Err(io::Error::other("Audio device has no capture or playback"));
            }
        };
        let mut jack = options.jack_command("jackd");
        jack.args(["-r", "-n", &options.server, "-d", "alsa", mode, &device.pcm])
            .args([
                "-r",
                &device.sample_rate.to_string(),
                "-p",
                &device.buffer_size.to_string(),
                "-n",
                PERIOD_COUNT,
            ])
            .stdin(Stdio::null())
            .stdout(process::log(&directory.join("jack.log"))?)
            .stderr(process::log(&directory.join("jack.log"))?);
        if device.bit_depth == 16 {
            jack.arg("-S");
        }
        let mut session = Self {
            jack: jack.spawn()?,
            engine: None,
            workers: Workers::default(),
        };
        if let Err(error) = session
            .start_engine(options, device, scan, config, directory)
            .await
        {
            session.stop().await;
            return Err(error);
        }
        Ok(session)
    }

    async fn start_engine(
        &mut self,
        options: &Options,
        device: &Device,
        scan: &Scan,
        config: &Configuration,
        directory: &Path,
    ) -> io::Result<()> {
        let deadline = Instant::now() + START_TIMEOUT;
        while !jack_ready(options).await {
            wait(&mut self.jack, deadline).await?;
        }
        let (capture, playback) = pcm_bit_depths(device).await;
        let depth = device.bit_depth;
        if depth != 0
            && ((device.capture && capture != depth) || (device.playback && playback != depth))
        {
            return Err(io::Error::other(format!(
                "The selected device did not open at {depth}-bit PCM."
            )));
        }
        if options.worker.is_some() {
            self.workers = match jack_sample_rate(options).await {
                Ok(rate) => Workers::start(scan, options, directory, rate).await,
                Err(error) => {
                    eprintln!("VST3 scanner unavailable: {error}");
                    let mut workers = Workers::default();
                    workers.error =
                        Some("The VST3 scanner could not start. See the launcher logs.".into());
                    workers
                }
            };
        } else {
            self.workers.error = Some("The launcher has no VST3 worker configured.".into());
        }
        let mut command = options.jack_command(&options.engine);
        command
            .arg(&options.socket)
            .env("KLANGKERN_DEVICE_PROFILE", &device.id)
            .env("KLANGKERN_CAPTURE_BITS", capture.to_string())
            .env("KLANGKERN_PLAYBACK_BITS", playback.to_string())
            .stdin(Stdio::null())
            .stdout(process::log(&directory.join("engine.log"))?)
            .stderr(process::log(&directory.join("engine.log"))?);
        configure_routes(&mut command, config, &device.id);
        self.workers.configure(&mut command);
        self.engine = Some(command.spawn()?);
        let child = self.engine.as_mut().expect("spawned engine");
        let deadline = Instant::now() + START_TIMEOUT;
        while !engine_ready(&options.socket) {
            wait(child, deadline).await?;
        }
        Ok(())
    }
}

async fn wait(process: &mut Child, deadline: Instant) -> io::Result<()> {
    if process.try_wait()?.is_some() || Instant::now() >= deadline {
        return Err(io::Error::other(
            "Audio process did not become ready. See the launcher logs.",
        ));
    }
    sleep(READY_POLL_INTERVAL).await;
    Ok(())
}

pub(super) async fn jack_ready(options: &Options) -> bool {
    timeout(
        process::COMMAND_TIMEOUT,
        options
            .jack_command("jack_lsp")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    )
    .await
    .is_ok_and(|status| status.is_ok_and(|status| status.success()))
}

async fn jack_sample_rate(options: &Options) -> io::Result<u32> {
    let output = timeout(
        process::COMMAND_TIMEOUT,
        options
            .jack_command("jack_samplerate")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output(),
    )
    .await??;
    if !output.status.success() {
        return Err(io::Error::other("Could not read the JACK sample rate"));
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .map_err(io::Error::other)
}

pub(super) fn engine_ready(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

async fn pcm_bit_depths(device: &Device) -> (u32, u32) {
    let Some((card, pcm)) = device
        .pcm
        .strip_prefix("hw:")
        .and_then(|name| name.split_once(','))
    else {
        return (0, 0);
    };
    let root = Path::new(ALSA_ROOT).join(card);
    let capture = if device.capture {
        pcm_depth(root.join(format!("pcm{pcm}c"))).await
    } else {
        0
    };
    let playback = if device.playback {
        pcm_depth(root.join(format!("pcm{pcm}p"))).await
    } else {
        0
    };
    (capture, playback)
}

async fn pcm_depth(root: PathBuf) -> u32 {
    let Ok(mut entries) = fs::read_dir(root).await else {
        return 0;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        if !entry.file_name().to_string_lossy().starts_with("sub") {
            continue;
        }
        if let Ok(parameters) = fs::read_to_string(entry.path().join("hw_params")).await {
            if let Some(depth) = parameters.lines().find_map(|line| {
                let format = line
                    .strip_prefix("format:")?
                    .trim_start()
                    .strip_prefix(['S', 'U'])?;
                let digits: String = format.chars().take_while(char::is_ascii_digit).collect();
                digits.parse().ok()
            }) {
                return depth;
            }
        }
    }
    0
}

fn configure_routes(command: &mut Command, config: &Configuration, id: &str) {
    let mut profile = Vec::new();
    if let Some(ports) = config
        .port_profiles
        .as_ref()
        .and_then(|profiles| profiles.get(id))
    {
        for (direction, ports) in [("capture", &ports.capture), ("playback", &ports.playback)] {
            for (channel, port) in ports {
                if (FIRST_CHANNEL..=MAX_ENGINE_CHANNELS).contains(channel)
                    && !port.chars().any(|c| c < ' ')
                {
                    profile.push(format!(
                        "{direction} {channel} {}",
                        serde_json::Value::String(port.clone())
                    ));
                }
            }
        }
    }
    let patch = config
        .patchbays
        .as_ref()
        .and_then(|patches| patches.get(id));
    let mut mixer = Vec::new();
    if let Some(routes) = patch
        .and_then(|map| map.get(MIXER_PATCHBAY))
        .and_then(|bay| bay.get("outputSources"))
        .and_then(serde_json::Value::as_object)
    {
        for (channel, source) in routes {
            if let (Ok(channel), Some(source)) = (channel.parse::<u32>(), source.as_u64()) {
                if (FIRST_CHANNEL..=MAX_ENGINE_CHANNELS).contains(&channel)
                    && source <= u64::from(MAX_ENGINE_CHANNELS)
                {
                    mixer.push(format!("{channel} {source}"));
                }
            }
        }
    }
    command
        .env("KLANGKERN_PORT_PROFILE", profile.join("\n"))
        .env("KLANGKERN_MIXER_PATCH", mixer.join("\n"))
        .env(
            "KLANGKERN_EFFECT_RACK_PLUGINS",
            patch
                .and_then(|map| map.get(EFFECT_RACK_PATCHBAY))
                .and_then(|patch| serde_json::from_value::<Rack>(patch.clone()).ok())
                .map(rack_settings)
                .unwrap_or_default(),
        );
}

fn rack_settings(rack: Rack) -> String {
    let mut rack = expand_saved_rack(rack);
    for slot in &mut rack.slots {
        if slot.kind == 0 || slot.color_hue.is_some_and(|hue| hue >= 360) {
            slot.color_hue = None;
        }
    }
    if !valid_rack(&rack) {
        return String::new();
    }
    let mut values = Vec::new();
    for slot in &rack.slots {
        values.extend([
            slot.kind.to_string(),
            slot.sources.to_string(),
            u8::from(slot.bypass).to_string(),
            slot.parameters.len().to_string(),
        ]);
        values.extend(slot.parameters.iter().map(ToString::to_string));
    }
    values.extend(rack.routes.iter().map(ToString::to_string));
    values.extend(
        rack.slots
            .iter()
            .map(|slot| slot.wet.unwrap_or(1.0).to_string()),
    );
    values.extend(
        rack.slots
            .iter()
            .map(|slot| slot.right_sources.map_or(-1, i64::from).to_string()),
    );
    values.extend(
        rack.slots
            .iter()
            .map(|slot| slot.color_hue.map_or(-1, i64::from).to_string()),
    );
    for slot in &rack.slots {
        for sources in [&slot.extended_sources, &slot.extended_right_sources] {
            values.push(sources.len().to_string());
            values.extend(sources.iter().map(ToString::to_string));
        }
    }
    values.join(" ")
}
