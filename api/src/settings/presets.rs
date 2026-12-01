use super::*;
use crate::{
    endpoints::{engine_error, route_message, valid_rack},
    engine::wire::{Error, Status},
};
use std::time::{Duration, Instant};

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Sections {
    audio: bool,
    mixer: bool,
    effects: bool,
}

impl Sections {
    fn any(&self) -> bool {
        self.audio || self.mixer || self.effects
    }
}

#[derive(Deserialize)]
pub struct Save {
    name: Option<String>,
    #[serde(flatten)]
    sections: Sections,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SavedPreset {
    name: String,
    saved_at: DateTime<Utc>,
    audio: Option<AudioSelection>,
    mixer: Option<MixerPreset>,
    effects: Option<EffectsPreset>,
}

impl SavedPreset {
    fn describe(&self, id: Uuid) -> JsonValue {
        json!({"id": id, "name": self.name, "savedAt": self.saved_at,
            "sections": {"audio": self.audio.is_some(), "mixer": self.mixer.is_some(), "effects": self.effects.is_some()}})
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Input {
    gain: f32,
    port: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Output {
    volume: f32,
    mute: bool,
    solo: bool,
    source: u32,
    port: String,
    low: f32,
    mid: f32,
    high: f32,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct MixerPreset {
    device_profile: String,
    inputs: Vec<Input>,
    outputs: Vec<Output>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EffectsPreset {
    capture_channels: usize,
    playback_channels: Option<usize>,
    rack: Option<Rack>,
}

fn capture_count(status: &Status) -> usize {
    status.capture_ports.len().min(status.channels.len())
}
fn playback_count(status: &Status) -> usize {
    status.playback_ports.len().min(status.channels.len())
}

impl MixerPreset {
    pub(super) fn capture(status: &Status) -> Self {
        let inputs = status
            .channels
            .iter()
            .take(capture_count(status))
            .map(|channel| Input {
                gain: channel.gain,
                port: channel.capture_port.clone().unwrap_or_default(),
            })
            .collect();
        let outputs = status
            .channels
            .iter()
            .take(playback_count(status))
            .map(|channel| Output {
                volume: channel.volume,
                mute: channel.mute,
                solo: channel.solo,
                source: if channel.source as usize <= capture_count(status) {
                    channel.source
                } else {
                    0
                },
                port: channel.playback_port.clone().unwrap_or_default(),
                low: channel.low,
                mid: channel.mid,
                high: channel.high,
            })
            .collect();
        Self {
            device_profile: status.device_profile.clone().unwrap_or_default(),
            inputs,
            outputs,
        }
    }
}

impl EffectsPreset {
    fn capture(status: &Status) -> Self {
        let rack = status.effect_rack.clone().map(|mut rack| {
            rack.revision = 0;
            rack
        });
        Self {
            capture_channels: capture_count(status),
            playback_channels: Some(playback_count(status)),
            rack,
        }
    }
}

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
                && name.encode_utf16().count() <= 80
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
        mixer: status
            .as_ref()
            .filter(|_| sections.mixer)
            .map(MixerPreset::capture),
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
        [(axum::http::header::LOCATION, "/api/presets")],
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
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(PresetError::Conflict(detail)) => conflict(&detail),
        Err(PresetError::Storage) => unavailable("Could not save the loaded configuration."),
        Err(PresetError::Recovery) => unavailable(
            "Could not finish loading or restore the previous preset state. Verify the mixer before unmuting.",
        ),
    }
}

#[derive(Debug)]
pub(super) enum PresetError {
    Conflict(String),
    Storage,
    Recovery,
}

fn rejected(detail: impl Into<String>) -> PresetError {
    PresetError::Conflict(detail.into())
}

impl From<io::Error> for PresetError {
    fn from(_: io::Error) -> Self {
        Self::Storage
    }
}

impl Settings {
    async fn apply_preset(
        &self,
        engine: &Engine,
        original: &Configuration,
        audio: Option<&AudioSelection>,
        mut mixer: Option<MixerPreset>,
        mut effects: Option<EffectsPreset>,
    ) -> Result<(), PresetError> {
        let runtime = self.runtime().await;
        let device = match audio {
            Some(audio) => Some(resolve_device(audio).await?),
            None => None,
        };
        let switch = device.as_ref().is_some_and(|device| {
            !device.same_audio(original.device.as_ref())
                || runtime.as_ref().is_some_and(|runtime| {
                    runtime.active.as_ref() != Some(&device.id)
                        || !device.same_audio(runtime.last_good.as_ref())
                })
        });
        if switch && runtime.is_none() {
            return Err(rejected(
                "Start the audio launcher before loading a different audio configuration.",
            ));
        }
        if !switch && mixer.is_none() && effects.is_none() {
            return Ok(());
        }

        let before = engine.status().await;
        if before.is_none() && (!switch || mixer.is_some() || effects.is_some()) {
            return Err(rejected("Wait until the audio engine is online."));
        }
        if !switch
            && runtime.as_ref().is_some_and(|runtime| {
                runtime.active.is_none()
                    || runtime.active.as_ref()
                        != before
                            .as_ref()
                            .and_then(|status| status.device_profile.as_ref())
                    || runtime.active.as_ref() != original.device.as_ref().map(|dev| &dev.id)
                    || !runtime
                        .last_good
                        .as_ref()
                        .is_some_and(|dev| dev.same_audio(original.device.as_ref()))
            })
        {
            return Err(rejected(
                "Wait until the selected audio settings are active.",
            ));
        }
        if switch
            && mixer.as_ref().is_some_and(|mixer| {
                device
                    .as_ref()
                    .is_some_and(|device| mixer.device_profile != device.id)
            })
        {
            return Err(rejected(
                "The mixer preset belongs to a different audio device.",
            ));
        }

        let mut settings = original.clone();
        let mut wrote = false;
        let mut attempted = false;
        let result = async {
            let current = if let Some(mut device) = device.filter(|_| switch) {
                device.revision = Some(Uuid::new_v4());
                settings.device = Some(device.clone());
                self.write_configuration(&settings).await?;
                self.audio_version.fetch_add(1, Ordering::Relaxed);
                wrote = true;
                let restart = runtime.as_ref().is_none_or(|runtime| {
                    runtime.active.as_ref() != Some(&device.id)
                        || !device.same_audio(runtime.last_good.as_ref())
                });
                let current = self.wait_for_audio(engine, &device, restart, None).await?;
                if let Some(before) = before
                    .as_ref()
                    .filter(|before| before.device_profile == current.device_profile)
                {
                    mixer.get_or_insert_with(|| MixerPreset::capture(before));
                    effects.get_or_insert_with(|| EffectsPreset::capture(before));
                }
                current
            } else {
                before
                    .clone()
                    .ok_or_else(|| rejected("Wait until the audio engine is online."))?
            };
            validate(&current, mixer.as_ref(), effects.as_ref())?;
            if mixer.is_some() || effects.is_some() {
                attempted = true;
                apply(engine, &current, mixer.as_ref(), effects.as_ref()).await?;
                if runtime.is_some() {
                    store_routing(
                        &mut settings,
                        current.device_profile.as_deref().unwrap_or_default(),
                        mixer.as_ref(),
                        effects.as_ref(),
                    );
                    self.write_configuration(&settings).await?;
                    wrote = true;
                }
                restore_mutes(engine, &current, mixer.as_ref()).await?;
            }
            Ok(())
        }
        .await;

        if result.is_err() && (wrote || attempted) {
            let previous_device = runtime
                .as_ref()
                .and_then(|runtime| runtime.last_good.as_ref());
            let switched = switch && wrote;
            let recovery: Result<(), PresetError> = async {
                let mut rollback = original.clone();
                if switched {
                    if let Some(previous_device) = previous_device {
                        let mut device = previous_device.clone();
                        device.revision = Some(Uuid::new_v4());
                        rollback.device = Some(device);
                    }
                }
                if wrote {
                    self.write_configuration(&rollback).await?;
                    if switched {
                        self.audio_version.fetch_add(1, Ordering::Relaxed);
                    }
                }
                let Some(before) = before.as_ref().filter(|_| switched || attempted) else {
                    return Ok(());
                };
                let current = match previous_device.filter(|_| switched) {
                    Some(device) => self.wait_for_audio(engine, device, false, None).await?,
                    None => engine
                        .status()
                        .await
                        .ok_or_else(|| rejected("The audio engine is unavailable."))?,
                };
                let previous_mixer = MixerPreset::capture(before);
                let mixer = (switched || mixer.is_some()).then_some(&previous_mixer);
                let effects =
                    (switched || effects.is_some()).then(|| EffectsPreset::capture(before));
                validate(&current, mixer, effects.as_ref())?;
                apply(engine, &current, mixer, effects.as_ref()).await?;
                if previous_mixer.outputs.len() != playback_count(&current) {
                    return Err(rejected("The previous mute layout is unavailable."));
                }
                restore_mutes(engine, &current, Some(&previous_mixer)).await
            }
            .await;
            if recovery.is_err() {
                if let Some(current) = engine.status().await {
                    let _ = set_mutes(engine, &current, |_| true).await;
                }
                return Err(PresetError::Recovery);
            }
        }
        result
    }

    pub(super) async fn wait_for_audio(
        &self,
        engine: &Engine,
        device: &Device,
        require_revision: bool,
        vst3_revision: Option<Uuid>,
    ) -> Result<Status, PresetError> {
        let start = Instant::now();
        loop {
            let runtime = self.runtime().await;
            if let Some(runtime) = runtime.as_ref().filter(|runtime| {
                runtime.active.as_ref() == Some(&device.id)
                    && device.same_audio(runtime.last_good.as_ref())
            }) {
                if (!require_revision
                    || runtime.last_good.as_ref().and_then(|dev| dev.revision) == device.revision)
                    && (vst3_revision.is_none() || runtime.vst3_revision == vst3_revision)
                {
                    if let Some(status) = engine.status().await.filter(|status| {
                        status.device_profile.as_ref() == Some(&device.id)
                            && status.sample_rate == device.sample_rate
                            && status.buffer_size == device.buffer_size
                    }) {
                        return Ok(status);
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
            if start.elapsed() >= Duration::from_secs(25) {
                return Err(rejected(
                    runtime
                        .and_then(|runtime| runtime.error)
                        .unwrap_or_else(|| {
                            "The preset audio configuration did not become active.".into()
                        }),
                ));
            }
        }
    }
}

async fn resolve_device(audio: &AudioSelection) -> Result<Device, PresetError> {
    let failure = || rejected("The audio device or format saved in the preset is unavailable.");
    let mut device = discover_devices()
        .await
        .into_iter()
        .find(|device| Some(&device.id) == audio.id.as_ref())
        .ok_or_else(failure)?;
    let (Some(rate), Some(buffer), Some(bits)) =
        (audio.sample_rate, audio.buffer_size, audio.bit_depth)
    else {
        return Err(failure());
    };
    if !device.set_format(rate, buffer, bits) {
        return Err(failure());
    }
    Ok(device)
}

fn store_routing(
    settings: &mut Configuration,
    device: &str,
    mixer: Option<&MixerPreset>,
    effects: Option<&EffectsPreset>,
) {
    settings.patchbay(device);
    if let Some(mixer) = mixer {
        let routes: BTreeMap<_, _> = (1..)
            .zip(mixer.outputs.iter().map(|output| output.source))
            .collect();
        settings
            .patchbay(device)
            .insert("mixer".into(), json!({"outputSources": routes}));
        *settings.ports(device) = PortProfile {
            capture: (1..)
                .zip(mixer.inputs.iter().map(|input| input.port.clone()))
                .collect(),
            playback: (1..)
                .zip(mixer.outputs.iter().map(|output| output.port.clone()))
                .collect(),
        };
    }
    if let Some(rack) = effects.and_then(|effects| effects.rack.as_ref()) {
        store_rack(settings, device, rack);
    }
}

pub(super) fn validate(
    current: &Status,
    mixer: Option<&MixerPreset>,
    effects: Option<&EffectsPreset>,
) -> Result<(), PresetError> {
    if let Some(mixer) = mixer {
        if mixer.device_profile != current.device_profile.as_deref().unwrap_or_default()
            || mixer.inputs.len() != capture_count(current)
            || mixer.outputs.len() != playback_count(current)
        {
            return Err(rejected(
                "This mixer preset belongs to a different audio device or channel layout.",
            ));
        }
        if mixer
            .inputs
            .iter()
            .any(|input| !input.port.is_empty() && !current.capture_ports.contains(&input.port))
            || mixer.outputs.iter().any(|output| {
                !output.port.is_empty() && !current.playback_ports.contains(&output.port)
            })
        {
            return Err(rejected(
                "A physical port saved in this mixer preset is unavailable.",
            ));
        }
    }

    if let Some(effects) = effects {
        if effects.capture_channels != capture_count(current)
            || effects
                .playback_channels
                .is_some_and(|count| count != playback_count(current))
        {
            return Err(rejected(
                "This effects preset needs the same input and output channel counts.",
            ));
        }
        let (Some(mut rack), Some(live)) = (
            effects.rack.clone().filter(valid_rack),
            current.effect_rack.as_ref(),
        ) else {
            return Err(rejected(
                "The saved effects rack is unavailable or invalid.",
            ));
        };
        rack.revision = live.revision;
        if &rack != live {
            let mut required = BTreeMap::new();
            for kind in rack
                .slots
                .iter()
                .map(|slot| slot.kind)
                .filter(|kind| *kind != 0)
            {
                *required.entry(kind).or_insert(0) += 1;
            }
            for (kind, count) in required {
                let available = current
                    .effect_plugins
                    .iter()
                    .find(|plugin| plugin.kind == kind)
                    .is_some_and(|plugin| {
                        plugin.format != "vst3"
                            || current
                                .vst3_available_kinds
                                .iter()
                                .filter(|entry| **entry == kind)
                                .count()
                                >= count
                    });
                if !available {
                    return Err(rejected(
                        "A plugin or instance required by this effects preset is unavailable.",
                    ));
                }
            }
        }
    }
    Ok(())
}

pub(super) async fn apply(
    engine: &Engine,
    current: &Status,
    mixer: Option<&MixerPreset>,
    effects: Option<&EffectsPreset>,
) -> Result<(), PresetError> {
    let updates = changes(current, mixer);
    let rack = effects
        .and_then(|effects| effects.rack.clone())
        .and_then(|mut rack| {
            let live = current.effect_rack.as_ref()?;
            rack.revision = live.revision;
            (&rack != live).then_some(rack)
        });
    if updates.is_empty() && rack.is_none() {
        return Ok(());
    }
    set_mutes(engine, current, |_| true).await?;
    for update in updates {
        retry(|| engine.update(update.clone())).await?;
    }
    if let Some(rack) = rack {
        retry(|| engine.rack(rack.clone())).await?;
    }
    Ok(())
}

async fn restore_mutes(
    engine: &Engine,
    current: &Status,
    mixer: Option<&MixerPreset>,
) -> Result<(), PresetError> {
    set_mutes(engine, current, |index| {
        mixer.map_or(current.channels[index].mute, |mixer| {
            mixer.outputs[index].mute
        })
    })
    .await
}

async fn set_mutes(
    engine: &Engine,
    status: &Status,
    mute: impl Fn(usize) -> bool,
) -> Result<(), PresetError> {
    for (index, channel) in status
        .channels
        .iter()
        .take(playback_count(status))
        .enumerate()
    {
        let update = update(channel.id, Control::Mute, Value::Enabled(mute(index)));
        retry(|| engine.update(update.clone())).await?;
    }
    Ok(())
}

async fn retry<F, Fut>(mut send: F) -> Result<(), PresetError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Option<crate::engine::wire::Reply>>,
{
    let start = Instant::now();
    loop {
        let reply = send().await;
        if ack(&reply).is_some() {
            return Ok(());
        }
        if !matches!(
            engine_error(&reply),
            Error::OutputActive | Error::MutePending | Error::CaptureInUse
        ) || start.elapsed() >= Duration::from_secs(2)
        {
            return Err(rejected(route_message(&reply)));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn changes(current: &Status, mixer: Option<&MixerPreset>) -> Vec<ChannelUpdate> {
    let Some(mixer) = mixer else {
        return Vec::new();
    };
    let mut updates = Vec::new();
    for (input, live) in mixer.inputs.iter().zip(&current.channels) {
        if input.gain != live.gain {
            updates.push(update(live.id, Control::Gain, Value::Level(input.gain)));
        }
        if input.port != live.capture_port.as_deref().unwrap_or_default() {
            updates.push(update(
                live.id,
                Control::CapturePort,
                Value::Port(input.port.clone()),
            ));
        }
    }
    for (output, live) in mixer.outputs.iter().zip(&current.channels) {
        for (control, saved, live_value) in [
            (Control::Volume, output.volume, live.volume),
            (Control::Low, output.low, live.low),
            (Control::Mid, output.mid, live.mid),
            (Control::High, output.high, live.high),
        ] {
            if saved != live_value {
                updates.push(update(live.id, control, Value::Level(saved)));
            }
        }
        if output.solo != live.solo {
            updates.push(update(live.id, Control::Solo, Value::Enabled(output.solo)));
        }
        if output.source != live.source {
            updates.push(update(
                live.id,
                Control::Source,
                Value::Selection(output.source),
            ));
        }
        if output.port != live.playback_port.as_deref().unwrap_or_default() {
            updates.push(update(
                live.id,
                Control::PlaybackPort,
                Value::Port(output.port.clone()),
            ));
        }
    }
    updates
}
