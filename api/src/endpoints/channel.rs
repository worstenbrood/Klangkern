use super::{json_body::invalid_json, route_result};
use crate::{
    App,
    engine::wire::{ChannelUpdate, Control, channel_update::Value},
};
use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::Value as JsonValue;

use crate::engine::limits::FIRST_CHANNEL;

const DEFAULT_LEVEL: f32 = 0.0;
const DEFAULT_MUTE: bool = false;
const MIN_LEVEL: f32 = 0.0;
const MAX_GAIN: f32 = 2.0;
const MAX_VOLUME: f32 = 1.412_537_6;
const MAX_EQ_DB: f32 = 12.0;
const MAX_PORT_NAME_BYTES: usize = 512;

pub const CHANNEL_CONTROLS: &[(&str, Control)] = &[
    ("gain", Control::Gain),
    ("volume", Control::Volume),
    ("mute", Control::Mute),
    ("solo", Control::Solo),
    ("source", Control::Source),
    ("physicalConnected", Control::Physical),
    ("capturePort", Control::CapturePort),
    ("playbackPort", Control::PlaybackPort),
    ("low", Control::Low),
    ("mid", Control::Mid),
    ("high", Control::High),
];

pub async fn channel(
    State(app): State<App>,
    Path(id): Path<String>,
    control: Control,
    body: Result<Json<serde_json::Map<String, JsonValue>>, JsonRejection>,
) -> Response {
    let Ok(id) = id.parse::<i32>() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let Json(body) = match body {
        Ok(body) => body,
        Err(error) => return invalid_json(error),
    };
    if id < FIRST_CHANNEL as i32 {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let raw = body
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("value"))
        .map(|(_, value)| value);
    let level = |default: Option<f32>, min, max| {
        let value = match raw {
            None => default,
            Some(JsonValue::String(value)) => value.parse().ok(),
            Some(value) => value.as_f64().map(|value| value as f32),
        }?;
        (min..=max).contains(&value).then_some(Value::Level(value))
    };
    let value = match control {
        Control::Gain => level(Some(DEFAULT_LEVEL), MIN_LEVEL, MAX_GAIN),
        Control::Volume => level(Some(DEFAULT_LEVEL), MIN_LEVEL, MAX_VOLUME),
        Control::Low | Control::Mid | Control::High => level(None, -MAX_EQ_DB, MAX_EQ_DB),
        Control::Mute => raw
            .map_or(Some(DEFAULT_MUTE), JsonValue::as_bool)
            .map(Value::Enabled),
        Control::Solo | Control::Physical => raw.and_then(JsonValue::as_bool).map(Value::Enabled),
        Control::Source => raw
            .and_then(|value| match value {
                JsonValue::String(value) => value.parse::<i32>().ok(),
                _ => value.as_i64().and_then(|value| i32::try_from(value).ok()),
            })
            .and_then(|value| u32::try_from(value).ok())
            .map(Value::Selection),
        Control::CapturePort | Control::PlaybackPort => raw
            .and_then(JsonValue::as_str)
            .filter(|value| {
                value.len() <= MAX_PORT_NAME_BYTES && !value.chars().any(char::is_control)
            })
            .map(|value| Value::Port(value.to_owned())),
        _ => None,
    };
    let Some(value) = value else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let update = update(id as u32, control, value);
    if matches!(
        control,
        Control::Source | Control::CapturePort | Control::PlaybackPort
    ) {
        app.settings.save_route(&app.engine, update).await
    } else {
        let _guard = app.settings.writes.lock().await;
        route_result(app.engine.update(update).await)
    }
}

pub fn update(channel: u32, control: Control, value: Value) -> ChannelUpdate {
    ChannelUpdate {
        channel,
        control: control.into(),
        value: Some(value),
    }
}
