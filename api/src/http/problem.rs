use axum::{
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};

const SERVICE_UNAVAILABLE_SECTION: &str = "15.6.4";
const CONFLICT_SECTION: &str = "15.5.10";
const BAD_REQUEST_SECTION: &str = "15.5.1";
const PROBLEM_CONTENT_TYPE: &str = "application/problem+json";
const RFC9110_SECTION_URL: &str = "https://tools.ietf.org/html/rfc9110#section-";

pub fn problem(status: StatusCode, detail: &str) -> Response {
    let title = match status {
        StatusCode::SERVICE_UNAVAILABLE => "Service Unavailable",
        StatusCode::CONFLICT => "Conflict",
        _ => "Bad Request",
    };
    let section = match status {
        StatusCode::SERVICE_UNAVAILABLE => SERVICE_UNAVAILABLE_SECTION,
        StatusCode::CONFLICT => CONFLICT_SECTION,
        _ => BAD_REQUEST_SECTION,
    };
    (
        status,
        [(header::CONTENT_TYPE, PROBLEM_CONTENT_TYPE)],
        axum::Json(serde_json::json!({
            "type": format!("{RFC9110_SECTION_URL}{section}"),
            "title": title, "status": status.as_u16(), "detail": detail,
        })),
    )
        .into_response()
}
