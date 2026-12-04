use super::routes;
use crate::{App, endpoints, settings, streaming};
use axum::{
    Router,
    extract::Request,
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, put},
};
use std::path::PathBuf;
use tower_http::services::{ServeDir, ServeFile};

const INDEX_FILE: &str = "index.html";

pub fn router(app: App, web: PathBuf) -> Router {
    let index = web.join(INDEX_FILE);
    let mut api = Router::new()
        .route(routes::STATUS, get(endpoints::status))
        .route(routes::STATUS_WS, get(streaming::connect))
        .route(routes::EFFECT_RACK, put(endpoints::rack))
        .route(routes::EFFECT_RACK_SETTINGS, put(settings::save_effect_rack_limit))
        .route(
            routes::AUDIO_SETTINGS,
            get(settings::get_audio).put(settings::save_audio),
        )
        .route(routes::VST3_SETTINGS, put(settings::save_vst3))
        .route(routes::WINDOWS_VST3_SETTINGS, put(settings::save_windows_vst3))
        .route(
            routes::PRESETS,
            get(settings::presets::list).post(settings::presets::save),
        )
        .route(
            routes::PRESET,
            axum::routing::delete(settings::presets::remove),
        )
        .route(
            routes::PRESET_LOAD,
            axum::routing::post(settings::presets::load),
        );
    for &(path, control) in endpoints::CHANNEL_CONTROLS {
        api = api.route(
            &format!("{}/{path}", routes::CHANNEL_PREFIX),
            put(move |state, id, body| endpoints::channel(state, id, control, body)),
        );
    }
    #[cfg(target_os = "linux")]
    let api = api.route(routes::VST3_LIBRARY, get(settings::vst3_library::list)
        .put(settings::vst3_library::upload).delete(settings::vst3_library::remove))
        .route(routes::VST3_LIBRARY_RESCAN, put(settings::vst3_library::rescan));
    #[cfg(target_os = "linux")]
    let api = api.route(
        routes::EFFECT_EDITOR_WS,
        get(crate::editor_preview::connect),
    );
    let mut router = api
        .route_layer(middleware::from_fn(finish_writes))
        .with_state(app);
    for &view in routes::WEB_VIEWS {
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
