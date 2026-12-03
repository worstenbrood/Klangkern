use super::{
    EffectsPreset, MixerPreset, PresetError, apply, playback_count, rejected, restore_mutes,
    set_mutes, validate,
};
use crate::{
    engine::Engine, engine::wire::Status, settings::AudioSelection, settings::Configuration,
    settings::Device, settings::PortProfile, settings::Settings, settings::discover_devices,
    settings::store_rack,
    settings::routing::{occupied_slots, rack_limit_message},
};
use serde_json::json;
use std::{collections::BTreeMap, sync::atomic::Ordering, time::Duration, time::Instant};
use uuid::Uuid;

use crate::engine::limits::FIRST_CHANNEL;

const AUDIO_SWITCH_POLL_INTERVAL: Duration = Duration::from_millis(150);
const AUDIO_SWITCH_TIMEOUT: Duration = Duration::from_secs(25);

impl Settings {
    pub(super) async fn apply_preset(
        &self,
        engine: &Engine,
        original: &Configuration,
        audio: Option<&AudioSelection>,
        mut mixer: Option<MixerPreset>,
        mut effects: Option<EffectsPreset>,
    ) -> Result<(), PresetError> {
        let limit = original.effect_rack_limit();
        if effects.as_ref().and_then(|effects| effects.rack.as_ref())
            .is_some_and(|rack| occupied_slots(rack) > limit)
        {
            return Err(rejected(rack_limit_message(limit)));
        }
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

    pub(in crate::settings) async fn wait_for_audio(
        &self,
        engine: &Engine,
        device: &Device,
        require_revision: bool,
        vst3_revision: Option<Uuid>,
    ) -> Result<Status, PresetError> {
        let start = Instant::now();
        #[cfg(target_os = "linux")]
        let audio_switch_timeout =
            AUDIO_SWITCH_TIMEOUT + crate::settings::supervisor::windows_scan_budget();
        #[cfg(not(target_os = "linux"))]
        let audio_switch_timeout = AUDIO_SWITCH_TIMEOUT;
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
            tokio::time::sleep(AUDIO_SWITCH_POLL_INTERVAL).await;
            if start.elapsed() >= audio_switch_timeout {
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
        let routes: BTreeMap<_, _> = (FIRST_CHANNEL..)
            .zip(mixer.outputs.iter().map(|output| output.source))
            .collect();
        settings.patchbay(device).insert(
            crate::settings::MIXER_PATCHBAY.into(),
            json!({"outputSources": routes}),
        );
        *settings.ports(device) = PortProfile {
            capture: (FIRST_CHANNEL..)
                .zip(mixer.inputs.iter().map(|input| input.port.clone()))
                .collect(),
            playback: (FIRST_CHANNEL..)
                .zip(mixer.outputs.iter().map(|output| output.port.clone()))
                .collect(),
        };
    }
    if let Some(rack) = effects.and_then(|effects| effects.rack.as_ref()) {
        store_rack(settings, device, rack);
    }
}
