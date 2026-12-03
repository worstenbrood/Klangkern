use super::catalog::{Editor, SHARED_DISPLAY_ENV, parse_editors};
use std::{io, path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::unix::pipe,
    process::{Child, ChildStdin, Command},
    sync::Mutex,
    time::timeout,
};

const START_TIMEOUT: Duration = Duration::from_secs(40);
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_DESCRIPTOR: u64 = 4096;
const WINDOW_TIMEOUT: Duration = Duration::from_secs(5);
const READY: &str = "WINDOWS_EDITOR_READY";
const CLOSED: &str = "WINDOWS_EDITOR_CLOSED";
const FAILED: &str = "WINDOWS_EDITOR_FAILED";
const TITLE: &str = "\"Klangkern Windows VST3 editor\"";
const LAUNCHER: &str = "KLANGKERN_WINDOWS_EDITOR_LAUNCHER";
const PROBE: &str = "KLANGKERN_WINDOWS_EDITOR_PROBE";
const API: &str = "KLANGKERN_WINDOWS_EDITOR_API";

pub(super) static WARM: Mutex<Option<WarmEditor>> = Mutex::const_new(None);

pub(super) struct WarmEditor {
    child: Child,
    control: Option<ChildStdin>,
    reusable: bool,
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
    ) -> io::Result<&'a Editor> {
        if let Some(previous) = warm.as_mut() {
            if previous.matches(entry) {
                return Ok(&warm.as_ref().unwrap().editor);
            }
            if previous.reusable {
                let pipe = previous.editor.pipe.as_deref().unwrap();
                let switched = async {
                    exchange(pipe, "CLOSE\n", CLOSED).await?;
                    open_window(entry, pipe).await
                }
                .await;
                match switched {
                    Ok(editor) => {
                        previous.editor = editor;
                        previous.window_lost = false;
                        return Ok(&warm.as_ref().unwrap().editor);
                    }
                    Err(error) => {
                        eprintln!("Recycling Windows editor host after switch failed: {error}");
                    }
                }
            }
            previous.stop().await?;
        }
        *warm = None;
        let reuse_host = std::env::var(SHARED_DISPLAY_ENV).as_deref() == Ok(entry.display.as_str());
        let mut child = Command::new("bash")
            .arg(configured(LAUNCHER)?)
            .arg(if reuse_host {
                "--windows-host"
            } else {
                "--windows-editor"
            })
            .arg(&entry.display)
            .arg(configured(PROBE)?)
            .arg(
                entry
                    .bundle
                    .as_deref()
                    .ok_or_else(|| io::Error::other("Missing editor bundle"))?,
            )
            .arg(&entry.class_id)
            .arg(configured(API)?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let control = child.stdin.take();
        let mut output = BufReader::new(child.stdout.take().unwrap()).take(MAX_DESCRIPTOR);
        let mut line = String::new();
        let ready = matches!(timeout(START_TIMEOUT, output.read_line(&mut line)).await,
            Ok(Ok(_)) if line.ends_with('\n'));
        let descriptor = if !ready {
            None
        } else if reuse_host {
            match open_window(entry, line.trim_end()).await {
                Ok(editor) => Some(editor),
                Err(error) => {
                    eprintln!("Opening editor in reusable Wine host: {error}");
                    None
                }
            }
        } else {
            parse_editors(&line).and_then(|mut items| items.pop())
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
                "Windows editor did not return a valid window",
            ));
        };
        editor.id = entry.id;
        *warm = Some(Self {
            child,
            control,
            reusable: reuse_host,
            window_lost: false,
            editor,
        });
        Ok(&warm.as_ref().unwrap().editor)
    }

    async fn stop(&mut self) -> io::Result<()> {
        self.control.take();
        timeout(STOP_TIMEOUT, self.child.wait())
            .await
            .map_err(|_| io::Error::other("Previous Windows editor is still stopping"))??;
        Ok(())
    }
}

async fn exchange(base: &str, request: &str, expected: &str) -> io::Result<()> {
    let response = pipe::OpenOptions::new().open_receiver(format!("{base}.out"))?;
    let mut command = pipe::OpenOptions::new().open_sender(format!("{base}.in"))?;
    command.write_all(request.as_bytes()).await?;
    let mut response = BufReader::new(response).take(MAX_DESCRIPTOR);
    let mut line = String::new();
    let response_timeout = if expected == CLOSED {
        STOP_TIMEOUT
    } else {
        START_TIMEOUT
    };
    timeout(response_timeout, async {
        while response.read_line(&mut line).await? != 0 {
            match line.trim_end() {
                value if value == expected => return Ok(()),
                FAILED => return Err(io::Error::other("Windows plug-in rejected its editor")),
                _ => line.clear(),
            }
        }
        Err(io::Error::other(
            "Windows editor host closed its response pipe",
        ))
    })
    .await
    .map_err(|_| io::Error::other(format!("Windows editor host did not report {expected}")))?
}

async fn open_window(entry: &Editor, base: &str) -> io::Result<Editor> {
    let bundle = entry
        .bundle
        .as_deref()
        .and_then(|path| Path::new(path).file_name())
        .and_then(|name| name.to_str())
        .filter(|name| !name.chars().any(char::is_control))
        .ok_or_else(|| io::Error::other("Invalid Windows editor bundle"))?;
    exchange(
        base,
        &format!("OPEN\t{bundle}\t{}\n", entry.class_id),
        READY,
    )
    .await?;
    let window = timeout(WINDOW_TIMEOUT, async {
        loop {
            let output = Command::new("xwininfo")
                .args(["-display", &entry.display, "-root", "-tree"])
                .kill_on_drop(true)
                .output()
                .await?;
            if let Some(window) = String::from_utf8_lossy(&output.stdout)
                .lines()
                .find(|line| line.contains(TITLE))
                .and_then(|line| line.split_whitespace().next())
            {
                return Ok::<_, io::Error>(window.to_owned());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| io::Error::other("Wine did not map the editor window"))??;
    let descriptor = format!(
        "{}\t{window}\t{}\t{}\t{base}\treusable",
        entry.display, entry.class_id, entry.title
    );
    parse_editors(&descriptor)
        .and_then(|mut editors| editors.pop())
        .map(|mut editor| {
            editor.id = entry.id;
            editor
        })
        .ok_or_else(|| io::Error::other("Invalid Windows editor window"))
}
