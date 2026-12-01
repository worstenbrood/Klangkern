use super::{decode_body, rack_body::RackBody};
use crate::{App, engine::wire::Rack};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::Value as JsonValue;

use crate::engine::limits::MAX_ENGINE_CHANNELS;

const RACK_SLOTS: u32 = 8;
const DISCONNECT_BIT: u32 = MAX_ENGINE_CHANNELS + RACK_SLOTS;
const LAST_SOURCE: u32 = DISCONNECT_BIT + 1 + RACK_SLOTS;
const SOURCE_MASK: u32 = ((1 << LAST_SOURCE) - 1) & !(1 << DISCONNECT_BIT);
const WET_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
const MAX_PARAMETERS: usize = 32;
const HUE_COUNT: u32 = 360;

pub fn valid_rack(rack: &Rack) -> bool {
    rack.slots.len() == RACK_SLOTS as usize
        && rack.routes.len() == MAX_ENGINE_CHANNELS as usize
        && rack.routes.iter().all(|route| *route <= LAST_SOURCE)
        && rack.slots.iter().all(|slot| {
            slot.kind <= i32::MAX as u32
                && slot.sources & !SOURCE_MASK == 0
                && slot
                    .right_sources
                    .is_none_or(|sources| sources & !SOURCE_MASK == 0)
                && slot.wet.is_none_or(|wet| WET_RANGE.contains(&wet))
                && slot
                    .color_hue
                    .is_none_or(|hue| slot.kind != 0 && hue < HUE_COUNT)
                && slot.parameters.len() <= MAX_PARAMETERS
                && slot.parameters.iter().all(|level| level.is_finite())
        })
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
                color_hue: slot.color_hue,
            })
            .collect(),
    };
    if !valid_rack(&rack) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    app.settings.save_rack(&app.engine, rack).await
}
