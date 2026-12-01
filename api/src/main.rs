mod endpoints;
mod engine;
mod settings;
mod streaming;
#[cfg(test)]
mod tests;

use axum::{
    Router,
    extract::Request,
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, put},
};
use engine::Engine;
use settings::Settings;
use std::{path::PathBuf, sync::Arc};
use tower_http::services::{ServeDir, ServeFile};

#[derive(Clone)]
struct App {
    engine: Engine,
    settings: Arc<Settings>,
    stream: streaming::StatusStream,
}

fn router(app: App, web: PathBuf) -> Router {
    let index = web.join("index.html");
    let mut api = Router::new()
        .route("/api/status", get(endpoints::status))
        .route("/api/status/ws", get(streaming::connect))
        .route("/api/effects/rack", put(endpoints::rack))
        .route(
            "/api/settings/audio",
            get(settings::get_audio).put(settings::save_audio),
        )
        .route("/api/settings/vst3", put(settings::save_vst3))
        .route(
            "/api/presets",
            get(settings::presets::list).post(settings::presets::save),
        )
        .route(
            "/api/presets/{id}",
            axum::routing::delete(settings::presets::remove),
        )
        .route(
            "/api/presets/{id}/load",
            axum::routing::post(settings::presets::load),
        );
    for &(path, control) in endpoints::CHANNEL_CONTROLS {
        api = api.route(
            &format!("/api/channels/{{id}}/{path}"),
            put(move |state, id, body| endpoints::channel(state, id, control, body)),
        );
    }
    let mut router = api
        .route_layer(middleware::from_fn(finish_writes))
        .with_state(app);
    for view in [
        "/",
        "/mixer",
        "/mixer/patchbay",
        "/effects",
        "/effects/patchbay",
        "/presets",
        "/settings",
    ] {
        router = router.route_service(view, ServeFile::new(&index));
    }
    router.fallback_service(
        ServeDir::new(web)
            .append_index_html_on_directories(false)
            .fallback(axum::routing::any(|| async { StatusCode::NOT_FOUND }))
            .call_fallback_on_method_not_allowed(true),
    )
}

async fn finish_writes(request: Request, next: Next) -> Response {
    if request.method().is_safe() {
        return next.run(request).await;
    }
    // A disconnected browser must not interrupt a change after the engine has applied it.
    tokio::spawn(next.run(request))
        .await
        .unwrap_or_else(|error| {
            eprintln!("API request failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        })
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = dirs::home_dir()
        .ok_or("Could not locate home directory")?
        .join(".klangkern");
    let engine = Engine(
        std::env::var_os("KLANGKERN_SOCKET")
            .map(PathBuf::from)
            .unwrap_or_else(|| directory.join("engine.sock")),
    );
    let settings = Arc::new(Settings::new(directory));
    let stream = streaming::StatusStream::start(engine.clone(), settings.clone());
    let web = std::env::var_os("KLANGKERN_WEB_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("web/dist"));
    let port = std::env::var("KLANGKERN_API_PORT")
        .ok()
        .map(|value| value.parse::<u16>())
        .transpose()?
        .unwrap_or(5080);
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    eprintln!(
        "Klangkern API listening on http://{}",
        listener.local_addr()?
    );
    axum::serve(
        listener,
        router(
            App {
                engine,
                settings,
                stream,
            },
            web,
        ),
    )
    .await?;
    Ok(())
}

pub fn problem(status: StatusCode, detail: &str) -> Response {
    let title = match status {
        StatusCode::SERVICE_UNAVAILABLE => "Service Unavailable",
        StatusCode::CONFLICT => "Conflict",
        _ => "Bad Request",
    };
    let section = match status {
        StatusCode::SERVICE_UNAVAILABLE => "15.6.4",
        StatusCode::CONFLICT => "15.5.10",
        _ => "15.5.1",
    };
    (
        status,
        [(header::CONTENT_TYPE, "application/problem+json")],
        axum::Json(serde_json::json!({
            "type": format!("https://tools.ietf.org/html/rfc9110#section-{section}"),
            "title": title, "status": status.as_u16(), "detail": detail,
        })),
    )
        .into_response()
}
