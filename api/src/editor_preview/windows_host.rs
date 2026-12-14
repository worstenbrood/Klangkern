use super::catalog::{Editor, MAX_EDITORS, parse_editors};
use std::{io, path::Path, process::Stdio, sync::OnceLock, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::unix::pipe,
    process::{Child, ChildStdin, Command},
    sync::{Mutex, broadcast, mpsc},
    task::JoinHandle,
    time::{sleep, timeout},
};

const START_TIMEOUT: Duration = Duration::from_secs(40);
const MAP_TIMEOUT: Duration = Duration::from_secs(5);
const MAP_POLL: Duration = Duration::from_millis(50);
const DESCRIPTOR_BYTES: u64 = 4096;
const RESPONSE_BYTES: u64 = 128;
const EDIT_QUEUE: usize = 128;

pub(super) static HOST: Mutex<Option<WindowsHost>> = Mutex::const_new(None);
static EDITS: OnceLock<broadcast::Sender<(u16, u32, f32)>> = OnceLock::new();

fn edits() -> &'static broadcast::Sender<(u16, u32, f32)> {
    EDITS.get_or_init(|| broadcast::channel(EDIT_QUEUE).0)
}

pub(super) fn subscribe() -> broadcast::Receiver<(u16, u32, f32)> {
    edits().subscribe()
}

pub(super) struct WindowsHost {
    child: Child,
    _control: ChildStdin,
    base: String,
    replies: mpsc::Receiver<(u16, bool)>,
    reader: JoinHandle<io::Result<()>>,
}

impl Drop for WindowsHost {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

impl WindowsHost {
    pub(super) async fn open(
        host: &mut Option<Self>,
        entry: &Editor,
        cache_limit: usize,
        backend: crate::settings::WindowsBackend,
    ) -> io::Result<Editor> {
        let running = host.as_mut().is_some_and(|host| {
            host.child.try_wait().is_ok_and(|status| status.is_none()) && !host.reader.is_finished()
        });
        if !running {
            *host = None;
            *host = Some(Self::start(entry, backend).await?);
        }
        let host = host.as_mut().unwrap();
        let bundle = entry
            .bundle
            .as_deref()
            .and_then(|path| Path::new(path).file_name())
            .and_then(|name| name.to_str())
            .filter(|name| !name.chars().any(char::is_control))
            .ok_or_else(|| io::Error::other("Invalid Windows editor bundle"))?;
        let (x, y) = entry.tile_position();
        let request = format!("OPEN {} {x} {y} {} {bundle}\n", entry.id, entry.class_id);
        let mut commands = pipe::OpenOptions::new().open_sender(format!("{}.in", host.base))?;
        commands.write_all(request.as_bytes()).await?;
        let ready = timeout(START_TIMEOUT, async {
            while let Some((id, success)) = host.replies.recv().await {
                if id == entry.id {
                    return success;
                }
            }
            false
        })
        .await;
        if !matches!(ready, Ok(true)) {
            let _ = commands
                .write_all(format!("CLOSE {}\n", entry.id).as_bytes())
                .await;
            return Err(io::Error::other("Wine did not open the requested editor"));
        }
        let title = format!("\"Klangkern Windows VST3 editor {}\"", entry.id);
        let window = timeout(MAP_TIMEOUT, async {
            loop {
                let output = Command::new("xwininfo")
                    .args(["-display", &entry.display, "-root", "-tree"])
                    .kill_on_drop(true)
                    .output()
                    .await?;
                if let Some(window) = String::from_utf8_lossy(&output.stdout)
                    .lines()
                    .find(|line| line.contains(&title))
                    .and_then(|line| line.split_whitespace().next())
                {
                    return Ok::<_, io::Error>(window.to_owned());
                }
                sleep(MAP_POLL).await;
            }
        })
        .await;
        let window = match window {
            Ok(Ok(window)) => window,
            _ => {
                let _ = commands
                    .write_all(format!("CLOSE {}\n", entry.id).as_bytes())
                    .await;
                return Err(io::Error::other("Wine did not map the requested editor"));
            }
        };
        let descriptor = format!(
            "{}\t{window}\t{}\t{}\t{}\treusable",
            entry.display, entry.class_id, entry.title, host.base
        );
        let editor = parse_editors(&descriptor)
            .and_then(|mut items| items.pop())
            .map(|mut editor| {
                editor.id = entry.id;
                editor
            })
            .ok_or_else(|| io::Error::other("Invalid Windows editor window"))?;
        // Paint after X11 has mapped the Wine drawable, including on a reused HWND.
        editor.set_visible(true)?;
        commands
            .write_all(format!("CACHE {cache_limit}\nREPAINT {}\n", entry.id).as_bytes())
            .await?;
        Ok(editor)
    }

    async fn start(entry: &Editor, backend: crate::settings::WindowsBackend) -> io::Result<Self> {
        let configured =
            |key| std::env::var_os(key).ok_or_else(|| io::Error::other(format!("Missing {key}")));
        let mut command = Command::new("bash");
        command
            .arg(configured("KLANGKERN_WINDOWS_EDITOR_LAUNCHER")?)
            .arg("--windows-host")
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
        backend.apply(&mut command);
        let mut child = command.spawn()?;
        let control = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap()).take(DESCRIPTOR_BYTES);
        let mut line = String::new();
        timeout(START_TIMEOUT, stdout.read_line(&mut line))
            .await
            .map_err(|_| io::Error::other("Windows editor host startup timed out"))??;
        let base = line.trim_end().to_owned();
        if !line.ends_with('\n') || !Path::new(&base).is_absolute() {
            return Err(io::Error::other("Invalid Windows host pipe"));
        }
        let output = pipe::OpenOptions::new().open_receiver(format!("{base}.out"))?;
        let (sender, replies) = mpsc::channel(MAX_EDITORS);
        let reader = tokio::spawn(read_output(output, sender));
        Ok(Self {
            child,
            _control: control,
            base,
            replies,
            reader,
        })
    }
}

async fn read_output(output: pipe::Receiver, replies: mpsc::Sender<(u16, bool)>) -> io::Result<()> {
    let mut output = BufReader::new(output);
    let mut line = String::new();
    loop {
        line.clear();
        if (&mut output)
            .take(RESPONSE_BYTES)
            .read_line(&mut line)
            .await?
            == 0
        {
            return Ok(());
        }
        if !line.ends_with('\n') {
            return Err(io::Error::other("Invalid Windows editor message"));
        }
        let mut fields = line.split_whitespace();
        let Some(operation) = fields.next() else {
            continue;
        };
        let Some(id) = fields
            .next()
            .and_then(|id| id.parse::<u16>().ok())
            .filter(|&id| id != 0 && usize::from(id) <= MAX_EDITORS)
        else {
            continue;
        };
        match operation {
            "READY" | "FAILED" => {
                let _ = replies.try_send((id, operation == "READY"));
            }
            "EDIT" => {
                if let (Some(parameter), Some(value)) = (
                    fields.next().and_then(|x| x.parse().ok()),
                    fields.next().and_then(|x| x.parse::<f32>().ok()),
                ) && (0.0..=1.0).contains(&value)
                {
                    let _ = edits().send((id, parameter, value));
                }
            }
            _ => {}
        }
    }
}
