use crate::{
    endpoints::ack, endpoints::route_result, endpoints::update, engine::Engine,
    engine::wire::ChannelUpdate, engine::wire::Control, engine::wire::Rack,
    engine::wire::channel_update::Value, settings::Configuration, settings::Settings,
    settings::config_failure, settings::conflict, settings::unavailable,
};
use axum::{http::StatusCode, response::IntoResponse, response::Response};
use serde_json::json;
use std::collections::BTreeMap;

impl Settings {
    pub async fn save_route(&self, engine: &Engine, change: ChannelUpdate) -> Response {
        let _guard = self.writes.lock().await;
        let Ok(mut config) = self.configuration().await else {
            return config_failure();
        };
        let Some(runtime) = self.runtime().await else {
            return route_result(engine.update(change).await);
        };
        let Some(active) = runtime
            .active
            .filter(|active| config.device.as_ref().is_some_and(|dev| dev.id == *active))
        else {
            return conflict("Wait until the selected audio device is active.");
        };
        let Some(status) = engine
            .status()
            .await
            .filter(|status| status.device_profile.as_deref() == Some(&active))
        else {
            return conflict("The audio device is changing. Try again.");
        };
        let Some(channel) = status
            .channels
            .iter()
            .find(|channel| channel.id == change.channel)
        else {
            return StatusCode::BAD_REQUEST.into_response();
        };
        let control = change.control();
        let prior = match change.value.as_ref() {
            Some(Value::Selection(source)) => {
                let mut routes: BTreeMap<_, _> = status
                    .channels
                    .iter()
                    .map(|channel| (channel.id, channel.source))
                    .collect();
                routes.insert(channel.id, *source);
                config.patchbay(&active).insert(
                    super::MIXER_PATCHBAY.into(),
                    json!({"outputSources": routes}),
                );
                Value::Selection(channel.source)
            }
            Some(Value::Port(port)) => {
                let ports = config.ports(&active);
                let (map, prior) = if control == Control::CapturePort {
                    (&mut ports.capture, &channel.capture_port)
                } else {
                    (&mut ports.playback, &channel.playback_port)
                };
                map.insert(channel.id, port.clone());
                Value::Port(prior.clone().unwrap_or_default())
            }
            _ => return StatusCode::BAD_REQUEST.into_response(),
        };
        let reply = engine.update(change).await;
        if ack(&reply).is_some() && self.write_configuration(&config).await.is_err() {
            engine.update(update(channel.id, control, prior)).await;
            return unavailable("Could not save the route on the Pi.");
        }
        route_result(reply)
    }

    pub async fn save_rack(&self, engine: &Engine, rack: Rack) -> Response {
        let _guard = self.writes.lock().await;
        let Ok(mut config) = self.configuration().await else {
            return config_failure();
        };
        let Some(runtime) = self.runtime().await else {
            return route_result(engine.rack(rack).await);
        };
        let status = engine.status().await;
        let Some(active) = runtime
            .active
            .filter(|active| config.device.as_ref().is_some_and(|dev| dev.id == *active))
        else {
            return conflict("Wait until the selected audio device is active.");
        };
        let Some(status) =
            status.filter(|status| status.device_profile.as_deref() == Some(&active))
        else {
            return conflict("Wait until the selected audio device is active.");
        };
        let Some(mut prior) = status.effect_rack else {
            return conflict("This engine does not support the effects rack.");
        };
        if config.windows_vst3_enabled == Some(false)
            && rack.slots.iter().enumerate().any(|(index, slot)| {
                config.windows_vst3_kinds.contains(&slot.kind)
                    && prior.slots.get(index).is_none_or(|previous| previous.kind != slot.kind)
            })
        {
            return conflict("Windows VST3 support is disabled.");
        }
        let reply = engine.rack(rack.clone()).await;
        if let Some(revision) = ack(&reply).and_then(|ack| ack.revision) {
            store_rack(&mut config, &active, &rack);
            if self.write_configuration(&config).await.is_err() {
                prior.revision = revision;
                engine.rack(prior).await;
                return unavailable("Could not save the effects rack on the Pi.");
            }
        }
        route_result(reply)
    }
}

pub(super) fn store_rack(config: &mut Configuration, device: &str, rack: &Rack) {
    config.patchbay(device).insert(
        super::EFFECT_RACK_PATCHBAY.into(),
        json!({"slots": rack.slots, "routes": rack.routes}),
    );
}
