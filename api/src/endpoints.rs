use axum::{
    Json,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use serde_json::{Value as JsonValue, json};

use crate::{
    App,
    engine::wire::{
        ChannelUpdate, Control, Error, Rack, Reply, Status, channel_update::Value, reply,
    },
    problem,
};

pub fn project(status: &Status, cpu: Option<f64>, configuration: Option<JsonValue>) -> JsonValue {
    let mut json = serde_json::to_value(status).expect("serializable wire status");
    json["cpuLoadPercent"] = json!(cpu);
    json["configuration"] = json!(configuration);
    json
}

pub async fn status(State(app): State<App>) -> Response {
    match app.engine.status().await {
        Some(status) => Json(project(&status, None, None)).into_response(),
        None => unavailable(),
    }
}

pub fn valid_rack(rack: &Rack) -> bool {
    const LAST_SOURCE: u32 = 25;
    const SOURCE_MASK: u32 = ((1 << LAST_SOURCE) - 1) & !(1 << 16);
    rack.slots.len() == 8
        && rack.routes.len() == 8
        && rack.routes.iter().all(|route| *route <= LAST_SOURCE)
        && rack.slots.iter().all(|slot| {
            slot.kind <= i32::MAX as u32
                && slot.sources & !SOURCE_MASK == 0
                && slot
                    .right_sources
                    .is_none_or(|sources| sources & !SOURCE_MASK == 0)
                && slot.wet.is_none_or(|wet| (0.0..=1.0).contains(&wet))
                && slot.parameters.len() <= 32
                && slot.parameters.iter().all(|level| level.is_finite())
        })
}

#[derive(Deserialize)]
struct RackBody {
    #[serde(default)]
    revision: u32,
    slots: Vec<SlotBody>,
    routes: Vec<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SlotBody {
    #[serde(default)]
    kind: u32,
    #[serde(default)]
    sources: u32,
    #[serde(default)]
    bypass: bool,
    parameters: Vec<f32>,
    wet: Option<f32>,
    right_sources: Option<u32>,
}

pub async fn rack(
    State(app): State<App>,
    body: Result<Json<JsonValue>, JsonRejection>,
) -> Response {
    let body: RackBody = match decode_body(body) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let rack = Rack {
        revision: body.revision,
        routes: body.routes,
        slots: body
            .slots
            .into_iter()
            .map(|slot| crate::engine::wire::RackSlot {
                kind: slot.kind,
                sources: slot.sources,
                bypass: slot.bypass,
                parameters: slot.parameters,
                wet: slot.wet,
                right_sources: slot.right_sources,
            })
            .collect(),
    };
    if !valid_rack(&rack) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    app.settings.save_rack(&app.engine, rack).await
}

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
    if id < 1 {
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
        Control::Gain => level(Some(0.0), 0.0, 2.0),
        Control::Volume => level(Some(0.0), 0.0, 1.412_537_6),
        Control::Low | Control::Mid | Control::High => level(None, -12.0, 12.0),
        Control::Mute => raw
            .map_or(Some(false), JsonValue::as_bool)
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
            .filter(|value| value.len() <= 512 && !value.chars().any(char::is_control))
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

// Match the JSON web defaults used by existing clients: case-insensitive keys
// and quoted numbers for numeric properties.
pub fn decode_body<T: serde::de::DeserializeOwned>(
    body: Result<Json<JsonValue>, JsonRejection>,
) -> Result<T, Response> {
    let Json(mut value) = body.map_err(invalid_json)?;
    if !value.is_object() {
        return Err(StatusCode::BAD_REQUEST.into_response());
    }
    normalize_object(&mut value);
    serde_json::from_value(value).map_err(|_| StatusCode::BAD_REQUEST.into_response())
}

fn normalize_object(value: &mut JsonValue) {
    const FIELDS: &[&str] = &[
        "id",
        "sampleRate",
        "bufferSize",
        "bitDepth",
        "directory",
        "name",
        "audio",
        "mixer",
        "effects",
        "revision",
        "slots",
        "routes",
        "kind",
        "sources",
        "bypass",
        "parameters",
        "wet",
        "rightSources",
    ];
    let Some(object) = value.as_object_mut() else {
        return;
    };
    for (key, mut value) in std::mem::take(object) {
        let field = FIELDS
            .iter()
            .copied()
            .find(|field| field.eq_ignore_ascii_case(&key))
            .unwrap_or(&key);
        match field {
            "slots" => {
                if let Some(slots) = value.as_array_mut() {
                    slots.iter_mut().for_each(normalize_object);
                }
            }
            "parameters" | "routes" => {
                if let Some(values) = value.as_array_mut() {
                    values.iter_mut().for_each(normalize_number);
                }
            }
            "sampleRate" | "bufferSize" | "bitDepth" | "revision" | "kind" | "sources" | "wet"
            | "rightSources" => normalize_number(&mut value),
            _ => {}
        }
        object.insert(field.to_owned(), value);
    }
}

fn normalize_number(value: &mut JsonValue) {
    if let Some(number) = value
        .as_str()
        .and_then(|value| value.parse::<serde_json::Number>().ok())
    {
        *value = JsonValue::Number(number);
    }
}

fn invalid_json(error: JsonRejection) -> Response {
    let status = match error.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    };
    status.into_response()
}

pub fn unavailable() -> Response {
    problem(StatusCode::SERVICE_UNAVAILABLE, "Audio engine unavailable")
}

pub fn ack(reply: &Option<Reply>) -> Option<&crate::engine::wire::Ack> {
    match reply.as_ref()?.result.as_ref()? {
        reply::Result::Ack(ack) => Some(ack),
        _ => None,
    }
}

pub fn engine_error(reply: &Option<Reply>) -> Error {
    match reply.as_ref().and_then(|reply| reply.result.as_ref()) {
        Some(reply::Result::Error(error)) => Error::try_from(*error).unwrap_or(Error::None),
        _ => Error::None,
    }
}

pub fn route_message(reply: &Option<Reply>) -> &'static str {
    if reply.is_none() {
        return "Audio engine unavailable.";
    }
    match engine_error(reply) {
        Error::ChannelUnavailable => "This channel is unavailable on the active audio device.",
        Error::OutputActive => "Mute this output before changing its routing.",
        Error::MutePending => "The output is still ramping to silence. Try again.",
        Error::PlaybackUnavailable => "The matching physical JACK port is unavailable.",
        Error::HardwarePortUnavailable => "That physical JACK port is unavailable.",
        Error::HardwareSettingsWriteFailed => {
            "Could not save the hardware port selection on the Pi."
        }
        Error::CaptureInUse => {
            "Mute all outputs fed by this input before changing its hardware port."
        }
        Error::JackConnectionFailed => "JACK could not change the connection.",
        Error::InvalidRack => {
            "Check plugin parameters, use existing jacks and avoid feedback loops."
        }
        Error::StaleRack => "The rack changed. Try again with the latest settings.",
        Error::Vst3Unavailable => "No free VST3 worker is available for this effect.",
        _ => "Invalid engine command.",
    }
}

pub fn route_result(reply: Option<Reply>) -> Response {
    if reply.is_none() {
        return unavailable();
    }
    if let Some(ack) = ack(&reply) {
        return Json(match ack.revision {
            Some(revision) => json!({"ok": true, "revision": revision}),
            None => json!({"ok": true}),
        })
        .into_response();
    }
    let status = match engine_error(&reply) {
        Error::None | Error::ChannelUnavailable | Error::InvalidRequest => StatusCode::BAD_REQUEST,
        _ => StatusCode::CONFLICT,
    };
    problem(status, route_message(&reply))
}
