use super::{decode_body, rack_body::RackBody};
use crate::{App, engine::wire::Rack};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::Value as JsonValue;

use crate::engine::limits::{LEGACY_RACK_SLOTS, MAX_EFFECT_PARAMETERS, MAX_ENGINE_CHANNELS, RACK_SLOTS};

const DISCONNECT_BIT: u32 = MAX_ENGINE_CHANNELS + LEGACY_RACK_SLOTS;
const LAST_SOURCE: u32 = MAX_ENGINE_CHANNELS + 1 + 2 * RACK_SLOTS;
const LEGACY_MASK_WIDTH: u32 = 31;
const SOURCE_MASK: u32 = ((1 << LEGACY_MASK_WIDTH) - 1) & !(1 << DISCONNECT_BIT);
const PREVIOUS_RACK_SLOTS: usize = 11;
const WET_RANGE: std::ops::RangeInclusive<f32> = 0.0..=1.0;
const HUE_COUNT: u32 = 360;

pub fn expand_saved_rack(mut rack: Rack) -> Rack {
    if rack.slots.len() == LEGACY_RACK_SLOTS as usize || rack.slots.len() == PREVIOUS_RACK_SLOTS {
        rack.slots.resize_with(RACK_SLOTS as usize, Default::default);
    }
    rack
}

pub fn valid_rack(rack: &Rack) -> bool {
    rack.slots.len() == RACK_SLOTS as usize
        && rack.routes.len() == MAX_ENGINE_CHANNELS as usize
        && rack.routes.iter().all(|route| *route <= LAST_SOURCE)
        && rack.slots.iter().all(|slot| {
            slot.kind <= i32::MAX as u32
                && slot.sources & !SOURCE_MASK == 0
                && valid_extended_sources(&slot.extended_sources)
                && slot
                    .right_sources
                    .is_none_or(|sources| sources & !SOURCE_MASK == 0)
                && (slot.extended_right_sources.is_empty() || slot.right_sources.is_some())
                && valid_extended_sources(&slot.extended_right_sources)
                && slot.wet.is_none_or(|wet| WET_RANGE.contains(&wet))
                && slot
                    .color_hue
                    .is_none_or(|hue| slot.kind != 0 && hue < HUE_COUNT)
                && slot.parameters.len() <= MAX_EFFECT_PARAMETERS
                && slot.parameters.iter().all(|level| level.is_finite())
        })
}

fn valid_extended_sources(sources: &[u32]) -> bool {
    sources.len() <= (LAST_SOURCE - LEGACY_MASK_WIDTH) as usize
        && sources.iter().all(|source| (LEGACY_MASK_WIDTH + 1..=LAST_SOURCE).contains(source))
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
                extended_sources: slot.extended_sources,
                extended_right_sources: slot.extended_right_sources,
            })
            .collect(),
    };
    if !valid_rack(&rack) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    app.settings.save_rack(&app.engine, rack).await
}
