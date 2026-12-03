#[cfg(target_os = "linux")]
mod editor_preview;
mod endpoints;
mod engine;
mod http;
mod settings;
mod streaming;
#[cfg(target_os = "linux")]
mod worker_status;

#[cfg(test)]
mod tests;

use engine::Engine;
use http::{App, problem, router};
use settings::Settings;
use std::{path::PathBuf, sync::Arc};

const SETTINGS_DIRECTORY: &str = ".klangkern";
const SOCKET_ENV: &str = "KLANGKERN_SOCKET";
const DEFAULT_SOCKET_NAME: &str = "engine.sock";
const WEB_ROOT_ENV: &str = "KLANGKERN_WEB_ROOT";
const DEFAULT_WEB_ROOT: &str = "web/dist";
const API_PORT_ENV: &str = "KLANGKERN_API_PORT";
const DEFAULT_API_PORT: u16 = 5080;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = dirs::home_dir()
        .ok_or("Could not locate home directory")?
        .join(SETTINGS_DIRECTORY);
    let engine = Engine(
        std::env::var_os(SOCKET_ENV)
            .map(PathBuf::from)
            .unwrap_or_else(|| directory.join(DEFAULT_SOCKET_NAME)),
    );
    let settings = Arc::new(Settings::new(directory));
    settings.load_windows_vst3_visibility().await;
    let stream = streaming::StatusStream::start(engine.clone(), settings.clone());
    let web = std::env::var_os(WEB_ROOT_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_WEB_ROOT));
    let port = std::env::var(API_PORT_ENV)
        .ok()
        .map(|value| value.parse::<u16>())
        .transpose()?
        .unwrap_or(DEFAULT_API_PORT);
    let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    eprintln!(
        "Klangkern API listening on http://{}",
        listener.local_addr()?
    );
    #[cfg(target_os = "linux")]
    let supervisor = settings::AudioSupervisor::start(settings.clone(), engine.0.clone()).await?;
    let server = axum::serve(
        listener,
        router(
            App {
                engine,
                settings,
                stream,
            },
            web,
        ),
    );
    #[cfg(target_os = "linux")]
    if let Some(supervisor) = supervisor {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        let result = tokio::select! {
            result = server => result,
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        };
        supervisor.shutdown().await;
        return result.map_err(Into::into);
    }
    server.await?;
    Ok(())
}
