use super::catalog::{Editor, parse_editors};
use std::{io, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::{Child, ChildStdin, Command},
    sync::Mutex,
    time::timeout,
};

const START_TIMEOUT: Duration = Duration::from_secs(40);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_DESCRIPTOR: u64 = 4096;

pub(super) static WARM: Mutex<Option<WarmEditor>> = Mutex::const_new(None);

// The per-display launcher still isolates one Wine editor at a time.
pub(super) struct WarmEditor {
    child: Child,
    control: Option<ChildStdin>,
    window_lost: bool,
    pub(super) editor: Editor,
}

fn configured(key: &str) -> io::Result<std::ffi::OsString> {
    std::env::var_os(key).ok_or_else(|| io::Error::other(format!("Missing {key}")))
}

impl WarmEditor {
    pub(super) fn matches(&mut self, entry: &Editor) -> bool {
        self.control.is_some()
            && !self.window_lost
            && self.editor.id == entry.id
            && self.editor.class_id == entry.class_id
            && self.child.try_wait().is_ok_and(|status| status.is_none())
    }

    pub(super) fn invalidate(&mut self, id: u16) {
        if self.editor.id == id {
            self.window_lost = true;
        }
    }

    pub(super) async fn select<'a>(
        warm: &'a mut Option<Self>,
        entry: &Editor,
        backend: crate::settings::WindowsBackend,
    ) -> io::Result<&'a Editor> {
        if let Some(previous) = warm.as_mut() {
            if previous.matches(entry) {
                return Ok(&warm.as_ref().unwrap().editor);
            }
            previous.control.take();
            timeout(STOP_TIMEOUT, previous.child.wait())
                .await
                .map_err(|_| io::Error::other("Previous Windows editor is still stopping"))??;
        }
        *warm = Some(Self::start(entry, Some(backend)).await?);
        Ok(&warm.as_ref().unwrap().editor)
    }

    pub(super) async fn start(entry: &Editor, backend: Option<crate::settings::WindowsBackend>) -> io::Result<Self> {
        let mode = if entry.deferred_linux() { "--linux-editor" } else { "--windows-editor" };
        let mut command = Command::new("bash");
        command
            .arg(configured("KLANGKERN_WINDOWS_EDITOR_LAUNCHER")?)
            .arg(mode)
            .arg(&entry.display)
            .arg(configured("KLANGKERN_WINDOWS_EDITOR_PROBE")?)
            .arg(
                entry
                    .bundle
                    .as_deref()
                    .ok_or_else(|| io::Error::other("Missing editor bundle"))?,
            )
            .arg(&entry.class_id)
            .arg(configured("KLANGKERN_WINDOWS_EDITOR_API")?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if let Some(backend) = backend { backend.apply(&mut command); }
        let mut child = command.spawn()?;
        let control = child.stdin.take();
        let mut stdout = BufReader::new(child.stdout.take().unwrap()).take(MAX_DESCRIPTOR);
        let mut line = String::new();
        let descriptor = match timeout(START_TIMEOUT, stdout.read_line(&mut line)).await {
            Ok(Ok(_)) if line.ends_with('\n') => {
                parse_editors(&line).and_then(|mut items| items.pop())
            }
            _ => None,
        };
        let Some(mut editor) = descriptor.filter(|editor| {
            editor.class_id == entry.class_id
                && editor.display == entry.display
                && editor.pipe.is_some()
                && editor.bundle.is_none()
        }) else {
            drop(control);
            let _ = timeout(STOP_TIMEOUT, child.wait()).await;
            return Err(io::Error::other(
                "Editor launcher did not return a valid window",
            ));
        };
        editor.id = entry.id;
        Ok(Self {
            child,
            control,
            window_lost: false,
            editor,
        })
    }
}
