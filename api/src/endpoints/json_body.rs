use axum::{
    Json,
    extract::rejection::JsonRejection,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::Value as JsonValue;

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
        "stereoMixer",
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

pub(super) fn invalid_json(error: JsonRejection) -> Response {
    let status = match error.status() {
        StatusCode::UNPROCESSABLE_ENTITY => StatusCode::BAD_REQUEST,
        status => status,
    };
    status.into_response()
}
