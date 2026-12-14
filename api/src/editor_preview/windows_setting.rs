use crate::{Settings, settings::WindowsBackend};

pub(super) type Preference = (bool, WindowsBackend);
use std::{os::unix::fs::MetadataExt, sync::Arc, time::Duration};
use tokio::{
    fs,
    sync::{OnceCell, watch},
    time::sleep,
};

const POLL_INTERVAL: Duration = Duration::from_millis(250);
static ENABLED: OnceCell<watch::Receiver<Preference>> = OnceCell::const_new();

pub(super) async fn subscribe(settings: Arc<Settings>) -> watch::Receiver<Preference> {
    ENABLED
        .get_or_init(|| async move {
            let path = settings.configuration_path();
            let mut stamp = file_stamp(&path).await;
            let (sender, receiver) = watch::channel(settings.windows_preview_preference().await);
            tokio::spawn(async move {
                loop {
                    sleep(POLL_INTERVAL).await;
                    let current = file_stamp(&path).await;
                    if current == stamp {
                        continue;
                    }
                    stamp = current;
                    let preference = settings.windows_preview_preference().await;
                    sender.send_if_modified(|previous| {
                        let changed = *previous != preference;
                        *previous = preference;
                        changed
                    });
                }
            });
            receiver
        })
        .await
        .clone()
}

async fn file_stamp(path: &std::path::Path) -> Option<(u64, std::time::SystemTime)> {
    let metadata = fs::metadata(path).await.ok()?;
    Some((metadata.ino(), metadata.modified().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn preview_observes_settings_replaced_by_the_audio_api() {
        let directory = std::env::temp_dir().join(format!("kk-preview-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).await.unwrap();
        let settings = Arc::new(Settings::new(directory.clone()));
        let mut enabled = subscribe(settings.clone()).await;
        assert!(enabled.borrow_and_update().0);
        let new_config = directory.join("config.tmp");
        fs::write(&new_config, br#"{"windowsVst3Enabled":true,"windowsVst3Backend":"fex-arm64ec"}"#)
            .await
            .unwrap();
        fs::rename(new_config, settings.configuration_path())
            .await
            .unwrap();
        tokio::time::timeout(POLL_INTERVAL * 8, enabled.changed())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*enabled.borrow_and_update(), (true, WindowsBackend::FexArm64ec));
        fs::remove_dir_all(directory).await.unwrap();
    }
}
