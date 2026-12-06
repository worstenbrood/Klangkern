use rustix::{
    io::{Errno, Result},
    process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal},
};
use serde::Serialize;
use std::{fs, os::fd::OwnedFd};
use x11rb::protocol::xproto::{ConfigureWindowAux, ConnectionExt as _};

pub(super) const MAX_EDITORS: usize = 24;
pub(crate) const FILE: &str = "preview-catalog.json";

#[derive(Clone, PartialEq, Eq, serde::Deserialize, Serialize)]
pub(crate) struct CatalogEntry {
    pub class_id: String,
    pub title: String,
    pub bundle: std::path::PathBuf,
    pub windows: bool,
}

pub(super) fn from_scan(entries: &[CatalogEntry], display: &str) -> Vec<Editor> {
    entries.iter().take(MAX_EDITORS).enumerate().filter_map(|(index, entry)| {
        let bundle = entry.bundle.to_str()?.to_owned();
        if !entry.bundle.is_absolute() {
            return None;
        }
        Some(Editor {
            id: index as u16 + 1,
            title: entry.title.clone(),
            class_id: entry.class_id.to_ascii_uppercase(),
            display: display.to_owned(),
            window: 0,
            pipe: None,
            bundle: Some(bundle),
            process: if entry.windows { EditorProcess::External } else { EditorProcess::DeferredLinux },
        })
    }).collect()
}

pub(super) type LiveCatalog = (std::path::PathBuf, Vec<CatalogEntry>);

pub(super) async fn read_scan(path: &std::path::Path) -> Option<Vec<CatalogEntry>> {
    serde_json::from_slice(&tokio::fs::read(path).await.ok()?).ok()
}
const CLASS_ID_LENGTH: usize = 32;
const MAX_TITLE_BYTES: usize = 128;
const TILE_COLUMNS: i32 = 4;
const TILE_WIDTH: i32 = 1920;
const TILE_HEIGHT: i32 = 1200;
pub(super) const SHARED_DISPLAY_ENV: &str = "KLANGKERN_EDITOR_SHARED_DISPLAY";

#[derive(Serialize)]
pub(super) struct Editor {
    pub(super) id: u16,
    pub(super) title: String,
    #[serde(rename = "classId")]
    pub(super) class_id: String,
    #[serde(skip)]
    pub(super) display: String,
    #[serde(skip)]
    pub(super) window: u32,
    #[serde(skip)]
    pub(super) pipe: Option<String>,
    #[serde(skip)]
    pub(super) bundle: Option<String>,
    #[serde(skip)]
    process: EditorProcess,
}

enum EditorProcess {
    External,
    Managed(Option<OwnedFd>),
    Reusable,
    DeferredLinux,
}

impl Editor {
    pub(super) fn deferred_linux(&self) -> bool {
        matches!(self.process, EditorProcess::DeferredLinux)
    }

    pub(super) fn shared_windows(&self) -> bool {
        self.bundle.is_some()
            && !self.deferred_linux()
            && std::env::var(SHARED_DISPLAY_ENV).as_deref() == Ok(self.display.as_str())
    }

    pub(super) fn multiplexed(&self) -> bool {
        matches!(self.process, EditorProcess::Reusable)
    }

    pub(super) fn tile_position(&self) -> (i32, i32) {
        let tile = i32::from(self.id) - 1;
        (
            tile % TILE_COLUMNS * TILE_WIDTH,
            tile / TILE_COLUMNS * TILE_HEIGHT,
        )
    }

    pub(super) fn place_on_shared_display(
        &self,
        tile: i32,
    ) -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
        if self.window != 0
            && std::env::var(SHARED_DISPLAY_ENV).as_deref() == Ok(self.display.as_str())
        {
            let (connection, screen) = x11rb::connect(Some(&self.display))?;
            use x11rb::connection::Connection as _;
            let root = connection.setup().roots[screen].root;
            let mut toplevel = self.window;
            // The Linux worker reports the plug-in child so capture omits the host frame.
            loop {
                let parent = connection.query_tree(toplevel)?.reply()?.parent;
                if parent == root {
                    break;
                }
                if parent == 0 {
                    return Err("Cannot place an editor outside the window tree".into());
                }
                toplevel = parent;
            }
            connection
                .configure_window(
                    toplevel,
                    &ConfigureWindowAux::new()
                        .x(tile % TILE_COLUMNS * TILE_WIDTH)
                        .y(tile / TILE_COLUMNS * TILE_HEIGHT),
                )?
                .check()?;
        }
        Ok(())
    }

    pub(super) fn set_visible(&self, visible: bool) -> Result<()> {
        match &self.process {
            EditorProcess::External => Ok(()),
            EditorProcess::Reusable => {
                if visible {
                    let (display, _) =
                        x11rb::connect(Some(&self.display)).map_err(|_| Errno::IO)?;
                    return display
                        .map_window(self.window)
                        .map_err(|_| Errno::IO)?
                        .check()
                        .map_err(|_| Errno::IO);
                }
                use rustix::fs::{Mode, OFlags, open};
                let pipe = self.pipe.as_ref().ok_or(Errno::INVAL)?;
                let fd = open(
                    format!("{pipe}.in"),
                    OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
                    Mode::empty(),
                )?;
                // Wine can keep its X11 drawable mapped after the HWND is hidden.
                // Unmap before sending CLOSE, which can evict an older hidden HWND.
                if let Ok((display, _)) = x11rb::connect(Some(&self.display)) {
                    let _ = display.unmap_window(self.window).map(|request| request.check());
                }
                let command = format!("CLOSE {}\n", self.id);
                if rustix::io::write(&fd, command.as_bytes())? != command.len() {
                    return Err(Errno::IO);
                }
                Ok(())
            }
            EditorProcess::Managed(None) | EditorProcess::DeferredLinux => Err(Errno::SRCH),
            EditorProcess::Managed(Some(process)) => {
                pidfd_send_signal(process, if visible { Signal::CONT } else { Signal::STOP })
            }
        }
    }
}

fn editor_process(identity: &str) -> Option<OwnedFd> {
    let (pid, start) = identity.split_once(':')?;
    let pid = Pid::from_raw(pid.parse().ok()?)?;
    let process = pidfd_open(pid, PidfdFlags::empty()).ok()?;
    let stat = fs::read_to_string(format!("/proc/{}/stat", pid.as_raw_pid())).ok()?;
    let (_, fields) = stat.rsplit_once(") ")?;
    (fields.split_whitespace().nth(19)? == start).then_some(process)
}

pub(super) fn parse_editors(config: &str) -> Option<Vec<Editor>> {
    let mut editors: Vec<Editor> = Vec::new();
    for (index, line) in config.lines().enumerate() {
        let mut fields = line.split('\t');
        let display = fields.next()?;
        let window = fields.next()?;
        let class_id = fields.next()?;
        let title = fields.next()?;
        let pipe = fields
            .next()
            .filter(|path| !path.is_empty())
            .map(str::to_owned);
        let process = match fields.next() {
            Some("") => EditorProcess::External,
            Some("reusable") => EditorProcess::Reusable,
            Some("linux") => EditorProcess::DeferredLinux,
            Some(identity) => EditorProcess::Managed(editor_process(identity)),
            None => EditorProcess::External,
        };
        let bundle = fields
            .next()
            .filter(|path| path.starts_with('/'))
            .map(str::to_owned);
        if fields.next().is_some()
            || index >= MAX_EDITORS
            || class_id.len() != CLASS_ID_LENGTH
            || !class_id.bytes().all(|byte| byte.is_ascii_hexdigit())
            || title.is_empty()
            || title.len() > MAX_TITLE_BYTES
            || title.chars().any(char::is_control)
            || !display.strip_prefix(':').is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())
            })
        {
            return None;
        }
        let window = window
            .strip_prefix("0x")
            .and_then(|hex| u32::from_str_radix(hex, 16).ok())
            .or_else(|| window.parse().ok())
            .filter(|window| (*window == 0) == bundle.is_some())?;
        if matches!(process, EditorProcess::DeferredLinux) && bundle.is_none() {
            return None;
        }
        if window != 0
            && editors
                .iter()
                .any(|editor| editor.display == display && editor.window == window)
        {
            return None;
        }
        editors.push(Editor {
            id: index as u16 + 1,
            title: title.into(),
            class_id: class_id.to_ascii_uppercase(),
            display: display.into(),
            window,
            pipe,
            bundle,
            process,
        });
    }
    (!editors.is_empty()).then_some(editors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanned_linux_and_windows_editors_keep_their_bundle_and_class() {
        let entries = [
            CatalogEntry {
                class_id: "2046504473616c635145334400000000".into(),
                title: "3 Band EQ".into(),
                bundle: "/linux/3BandEQ.vst3".into(),
                windows: false,
            },
            CatalogEntry {
                class_id: "445046206173636c5145334400000000".into(),
                title: "3 Band EQ (Windows)".into(),
                bundle: "/windows/3BandEQ.vst3".into(),
                windows: true,
            },
        ];
        let editors = from_scan(&entries, ":96");
        assert!(editors[0].deferred_linux());
        assert!(!editors[1].deferred_linux());
        assert_ne!(editors[0].class_id, editors[1].class_id);
        assert_eq!(editors[0].bundle.as_deref(), Some("/linux/3BandEQ.vst3"));
        assert_eq!(editors[1].bundle.as_deref(), Some("/windows/3BandEQ.vst3"));
    }

    #[test]
    fn shared_display_accepts_multiple_deferred_windows() {
        let config = concat!(
            ":96\t0\t445046206173636C6272564D00000000\tMVerb\t\t\t/windows/MVerb.vst3\n",
            ":96\t0\t445046206173636C5145334400000000\tEQ\t\t\t/windows/EQ.vst3\n",
        );
        let editors = parse_editors(config).unwrap();
        assert_eq!(editors.len(), 2);
        assert_ne!(editors[0].id, editors[1].id);
    }
}
