use crate::problem;
use axum::{http::StatusCode, response::Response};

pub(super) fn unavailable(detail: &str) -> Response {
    problem(StatusCode::SERVICE_UNAVAILABLE, detail)
}
pub(super) fn conflict(detail: &str) -> Response {
    problem(StatusCode::CONFLICT, detail)
}
pub(super) fn config_failure() -> Response {
    unavailable("Could not read the audio configuration.")
}
