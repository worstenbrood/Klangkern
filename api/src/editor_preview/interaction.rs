use super::{
    Update,
    catalog::{Editor, SHARED_DISPLAY_ENV},
};
use crate::engine::limits::MAX_EFFECT_PARAMETERS;
use serde::Deserialize;
use std::io;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    net::unix::pipe,
    sync::mpsc,
    task::JoinHandle,
};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{self, ConnectionExt as _},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

const INPUT_QUEUE: usize = 16;
static SHARED_POINTER: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[derive(Deserialize)]
pub(super) struct Command {
    pub editor: u16,
    #[serde(flatten)]
    pub operation: Operation,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(super) enum Operation {
    Subscribe {
        active: bool,
    },
    Pointer {
        x: u16,
        y: u16,
        button: u8,
        pressed: bool,
    },
    Parameters {
        values: Vec<(u32, f32)>,
    },
}

pub(super) struct Input {
    pub(super) commands: mpsc::Sender<Operation>,
    reader: Option<JoinHandle<()>>,
    operator: JoinHandle<()>,
}

impl Input {
    pub(super) fn connect(
        editor: &Editor,
        generation: u64,
        updates: &mpsc::Sender<Update>,
    ) -> Option<Self> {
        let base = editor.pipe.clone()?;
        let (commands, requests) = mpsc::channel(INPUT_QUEUE);
        let display = editor.display.clone();
        let updates = updates.clone();
        let id = editor.id;
        let window = editor.window;
        let input = base.clone();
        let multiplexed = editor.multiplexed().then_some(id);
        let reader = multiplexed.is_none().then(|| {
            tokio::spawn(async move {
                if let Err(error) = edits(base, id, generation, updates).await {
                    eprintln!("VST3 editor preview {id} edit pipe: {error}");
                }
            })
        });
        let operator = tokio::task::spawn_blocking(move || {
            if let Err(error) = interact(&display, window, &input, multiplexed, requests) {
                eprintln!("VST3 editor preview {id} input: {error}");
            }
        });
        Some(Self {
            commands,
            reader,
            operator,
        })
    }

    pub(super) async fn stop(self) {
        drop(self.commands);
        if let Some(reader) = self.reader {
            reader.abort();
        }
        let _ = self.operator.await;
    }
}

async fn edits(
    base: String,
    id: u16,
    generation: u64,
    updates: mpsc::Sender<Update>,
) -> io::Result<()> {
    let source = pipe::OpenOptions::new().open_receiver(format!("{base}.out"))?;
    let mut source = BufReader::new(source);
    let mut buffer = Vec::with_capacity(64);
    loop {
        buffer.clear();
        if (&mut source)
            .take(64)
            .read_until(b'\n', &mut buffer)
            .await?
            == 0
        {
            break;
        }
        if buffer.last() != Some(&b'\n') {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid parameter message size",
            ));
        }
        let Ok(line) = std::str::from_utf8(&buffer) else {
            continue;
        };
        let line = line.trim_end();
        let Some((parameter, value)) = line.split_once(' ') else {
            continue;
        };
        let (Ok(parameter), Ok(value)) = (parameter.parse::<u32>(), value.parse::<f32>()) else {
            continue;
        };
        if (0.0..=1.0).contains(&value)
            && updates
                .send(Update::Parameter(id, generation, parameter, value))
                .await
                .is_err()
        {
            break;
        }
    }
    Ok(())
}

fn interact(
    display: &str,
    window: u32,
    base: &str,
    multiplexed: Option<u16>,
    mut commands: mpsc::Receiver<Operation>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};
    let (connection, screen) = x11rb::connect(Some(display))?;
    let root = connection.setup().roots[screen].root;
    if root == window {
        return Err("Cannot operate the root window".into());
    }
    let mut output = OpenOptions::new()
        .write(true)
        .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
        .open(format!("{base}.in"))?;
    let mut pressed_button = 0;
    let shared = std::env::var(SHARED_DISPLAY_ENV).as_deref() == Ok(display);
    while let Some(operation) = commands.blocking_recv() {
        match operation {
            Operation::Subscribe { active: false } if pressed_button != 0 => {
                let _guard = shared.then(|| {
                    SHARED_POINTER
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                });
                fake(
                    &connection,
                    root,
                    xproto::BUTTON_RELEASE_EVENT,
                    pressed_button,
                    0,
                    0,
                )?;
                finish_input(&connection, shared)?;
                pressed_button = 0;
            }
            Operation::Subscribe { .. } => {}
            Operation::Pointer {
                x,
                y,
                button,
                pressed,
            } => {
                if button > 5 || x > i16::MAX as u16 || y > i16::MAX as u16 {
                    continue;
                }
                let _guard = shared.then(|| {
                    SHARED_POINTER
                        .lock()
                        .unwrap_or_else(|error| error.into_inner())
                });
                let geometry = connection.get_geometry(window)?;
                let point = connection.translate_coordinates(window, root, x as i16, y as i16)?;
                let info = geometry.reply()?;
                let point = point.reply()?;
                if !point.same_screen || x >= info.width || y >= info.height {
                    continue;
                }
                fake(
                    &connection,
                    root,
                    xproto::MOTION_NOTIFY_EVENT,
                    0,
                    point.dst_x,
                    point.dst_y,
                )?;
                if button != 0
                    && ((pressed && pressed_button == 0) || (!pressed && pressed_button == button))
                {
                    fake(
                        &connection,
                        root,
                        if pressed {
                            xproto::BUTTON_PRESS_EVENT
                        } else {
                            xproto::BUTTON_RELEASE_EVENT
                        },
                        button,
                        point.dst_x,
                        point.dst_y,
                    )?;
                    pressed_button = if pressed { button } else { 0 };
                }
                finish_input(&connection, shared)?;
            }
            Operation::Parameters { values } => {
                if values.len() > MAX_EFFECT_PARAMETERS {
                    continue;
                }
                let mut lines = String::new();
                for (id, value) in values {
                    if (0.0..=1.0).contains(&value) {
                        use std::fmt::Write as _;
                        if let Some(editor) = multiplexed {
                            let _ = writeln!(lines, "PARAM {editor} {id} {value}");
                        } else {
                            let _ = writeln!(lines, "{id} {value}");
                        }
                    }
                }
                let _ = output.write_all(lines.as_bytes());
            }
        }
    }
    if pressed_button != 0 {
        let _guard = shared.then(|| {
            SHARED_POINTER
                .lock()
                .unwrap_or_else(|error| error.into_inner())
        });
        fake(
            &connection,
            root,
            xproto::BUTTON_RELEASE_EVENT,
            pressed_button,
            0,
            0,
        )?;
        finish_input(&connection, shared)?;
    }
    Ok(())
}

fn finish_input(
    connection: &RustConnection,
    shared: bool,
) -> Result<(), x11rb::errors::ReplyError> {
    if shared {
        connection.sync()?;
    } else {
        connection.flush()?;
    }
    Ok(())
}

fn fake(
    connection: &RustConnection,
    root: u32,
    kind: u8,
    detail: u8,
    x: i16,
    y: i16,
) -> Result<(), x11rb::errors::ConnectionError> {
    connection.xtest_fake_input(kind, detail, 0, root, x, y, 0)?;
    Ok(())
}
