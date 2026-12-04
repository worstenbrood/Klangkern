use crate::{
    engine::wire::{Error, Reply, reply},
    problem,
};
use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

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
        Error::RackResourcesUnavailable => "The engine could not reserve buffers for this rack.",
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
