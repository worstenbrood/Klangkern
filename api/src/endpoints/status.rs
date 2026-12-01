use super::unavailable;
use crate::{App, engine::project};
use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};

pub async fn status(State(app): State<App>) -> Response {
    match app.engine.status().await {
        Some(status) => Json(project(&status, None, None)).into_response(),
        None => unavailable(),
    }
}
