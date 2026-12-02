use super::Update;
use serde::Deserialize;
use std::io;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    net::unix::pipe,
    sync::mpsc,
};
use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{self, ConnectionExt as _},
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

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

pub(super) async fn edits(base: String, id: u16, updates: mpsc::Sender<Update>) -> io::Result<()> {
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
                .send(Update::Parameter(id, parameter, value))
                .await
                .is_err()
        {
            break;
        }
    }
    Ok(())
}

pub(super) fn interact(
    display: &str,
    window: u32,
    base: &str,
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
    while let Some(operation) = commands.blocking_recv() {
        match operation {
            Operation::Subscribe { .. } => {}
            Operation::Pointer {
                x,
                y,
                button,
                pressed,
            } => {
                let info = connection.get_geometry(window)?.reply()?;
                if x >= info.width || y >= info.height || button > 5 {
                    continue;
                }
                let point = connection
                    .translate_coordinates(window, root, x as i16, y as i16)?
                    .reply()?;
                if !point.same_screen {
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
                connection.flush()?;
            }
            Operation::Parameters { values } => {
                if values.len() > 32 {
                    continue;
                }
                let mut lines = String::new();
                for (id, value) in values {
                    if (0.0..=1.0).contains(&value) {
                        use std::fmt::Write as _;
                        let _ = writeln!(lines, "{id} {value}");
                    }
                }
                let _ = output.write_all(lines.as_bytes());
            }
        }
    }
    if pressed_button != 0 {
        fake(
            &connection,
            root,
            xproto::BUTTON_RELEASE_EVENT,
            pressed_button,
            0,
            0,
        )?;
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
