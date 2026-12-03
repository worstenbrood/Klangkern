use super::{EffectsPreset, MixerPreset, PresetError, capture_count, playback_count, rejected};
use crate::{
    endpoints::ack, endpoints::engine_error, endpoints::route_message, endpoints::update,
    endpoints::{expand_saved_rack, valid_rack}, engine::Engine, engine::wire::ChannelUpdate, engine::wire::Control,
    engine::wire::Error, engine::wire::Status, engine::wire::channel_update::Value,
};
use std::{collections::BTreeMap, time::Duration, time::Instant};

pub(in crate::settings) fn validate(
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
            effects.rack.clone().map(expand_saved_rack).filter(valid_rack),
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
                .filter(|kind| *kind != EMPTY_EFFECT_KIND)
            {
                *required.entry(kind).or_insert(0) += 1;
            }
            for (kind, count) in required {
                let available = current
                    .effect_plugins
                    .iter()
                    .find(|plugin| plugin.kind == kind)
                    .is_some_and(|plugin| {
                        plugin.format != VST3_FORMAT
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

pub(in crate::settings) async fn apply(
    engine: &Engine,
    current: &Status,
    mixer: Option<&MixerPreset>,
    effects: Option<&EffectsPreset>,
) -> Result<(), PresetError> {
    let updates = changes(current, mixer);
    let rack = effects
        .and_then(|effects| effects.rack.clone())
        .and_then(|rack| {
            let live = current.effect_rack.as_ref()?;
            let mut rack = expand_saved_rack(rack);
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

pub(super) async fn restore_mutes(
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

pub(super) async fn set_mutes(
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

use crate::engine::limits::EMPTY_EFFECT_KIND;

const CONTROL_RETRY_TIMEOUT: Duration = Duration::from_secs(2);
const CONTROL_RETRY_INTERVAL: Duration = Duration::from_millis(20);
const VST3_FORMAT: &str = "vst3";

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
        ) || start.elapsed() >= CONTROL_RETRY_TIMEOUT
        {
            return Err(rejected(route_message(&reply)));
        }
        tokio::time::sleep(CONTROL_RETRY_INTERVAL).await;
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
