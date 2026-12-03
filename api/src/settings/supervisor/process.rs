use rustix::process::{Pid, Signal, kill_process};
use std::{fs::OpenOptions, io, path::Path, process::Stdio, time::Duration};
use tokio::{process::Child, time::timeout};

const STOP_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const COMMAND_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) fn log(path: &Path) -> io::Result<Stdio> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map(Stdio::from)
}

pub(super) async fn stop(child: &mut Child) {
    if let Some(pid) = child.id().and_then(|id| Pid::from_raw(id as i32)) {
        let _ = kill_process(pid, Signal::TERM);
        if timeout(STOP_TIMEOUT, child.wait()).await.is_err() {
            let _ = child.kill().await;
        }
    }
}
