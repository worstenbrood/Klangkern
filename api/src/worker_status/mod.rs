mod processes;

use crate::engine::{Engine, wire::Status};
use processes::{Process, Processes, basename};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
};

const STREAM_MODE: &str = "--stream";
const EDITOR_MODE: &str = "--editor";
const SHARED_EDITOR_MODE: &str = "--editor-host";
const SCAN_MODE: &str = "--scan";
const API: &str = "klangkern-api";
const ENGINE: &str = "klangkern";
const WINDOWS: &str = " (Windows)";

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Services,
    LinuxAudio,
    WindowsAudio,
    LinuxEditors,
    WindowsEditors,
    Scanners,
}

impl Kind {
    const ORDER: [Self; 6] = [
        Self::Services,
        Self::LinuxAudio,
        Self::WindowsAudio,
        Self::LinuxEditors,
        Self::WindowsEditors,
        Self::Scanners,
    ];

    fn is_audio(self) -> bool {
        matches!(self, Self::LinuxAudio | Self::WindowsAudio)
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum Activity {
    Running,
    Paused,
    Bypassed,
    Starting,
    Unavailable,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Worker {
    name: String,
    pid: Option<u32>,
    activity: Activity,
    ram_bytes: Option<u64>,
}

#[derive(Serialize)]
struct Group {
    kind: Kind,
    workers: Vec<Worker>,
}

struct Row {
    kind: Kind,
    class_id: Option<String>,
    process: Worker,
}

struct Slot {
    name: String,
    kind: Kind,
    bypassed: bool,
    unavailable: bool,
}

pub(super) async fn sample(engine: &Engine) -> Option<serde_json::Value> {
    let (processes, status) = tokio::join!(
        tokio::task::spawn_blocking(Processes::read),
        engine.status()
    );
    let processes = processes.ok()?.ok()?;
    let groups = tokio::task::spawn_blocking({
        let socket = engine.0.clone();
        move || collect(&processes, &socket, status.as_ref())
    })
    .await
    .ok()?;
    serde_json::to_value(groups).ok()
}

fn collect(processes: &Processes, socket: &Path, status: Option<&Status>) -> Vec<Group> {
    let engine = processes
        .entries
        .values()
        .find(|p| p.name == ENGINE && p.args.get(1).is_some_and(|arg| Path::new(arg) == socket));
    let audio_api = engine
        .and_then(|engine| processes.parent(engine.pid))
        .filter(|p| p.name == API)
        .map_or_else(std::process::id, |p| p.pid);
    let catalog: HashMap<_, _> = status
        .into_iter()
        .flat_map(|status| &status.effect_plugins)
        .filter(|plugin| plugin.format == "vst3")
        .map(|plugin| {
            (
                plugin.id.to_ascii_uppercase(),
                plugin.name.trim_end_matches(WINDOWS),
            )
        })
        .collect();
    let mut rows = Vec::new();
    let mut counted_wine = HashSet::new();
    for process in processes
        .entries
        .values()
        .filter(|p| p.is_probe() && p.state != b'Z')
    {
        let audio = processes.ancestors(process.pid).any(|p| p.pid == audio_api);
        let preview = processes
            .ancestors(process.pid)
            .any(Process::is_preview_launcher);
        let windows = process.name == "probe.exe";
        let (kind, flag) = if audio && process.mode(STREAM_MODE).is_some() {
            (
                if windows {
                    Kind::WindowsAudio
                } else {
                    Kind::LinuxAudio
                },
                STREAM_MODE,
            )
        } else if preview && process.mode(SHARED_EDITOR_MODE).is_some() {
            (Kind::WindowsEditors, SHARED_EDITOR_MODE)
        } else if preview && process.mode(EDITOR_MODE).is_some() {
            (
                if windows {
                    Kind::WindowsEditors
                } else {
                    Kind::LinuxEditors
                },
                EDITOR_MODE,
            )
        } else if audio && process.mode(SCAN_MODE).is_some() {
            (Kind::Scanners, SCAN_MODE)
        } else {
            continue;
        };
        let wine_root = windows
            .then(|| {
                processes
                    .ancestors(process.pid)
                    .find(|p| p.is_wine_launcher())
            })
            .flatten();
        if let Some(root) = wine_root {
            if !counted_wine.insert(root.pid) {
                continue;
            }
        }
        let memory_pid = wine_root.map_or(process.pid, |root| root.pid);
        let mode = process.mode(flag).unwrap();
        let class_id = mode
            .checked_sub(1)
            .and_then(|i| process.args.get(i))
            .filter(|value| value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .map(|value| value.to_ascii_uppercase());
        let name = match flag {
            SHARED_EDITOR_MODE => "Shared Wine editor host",
            SCAN_MODE if windows => "Windows VST3 scanner",
            SCAN_MODE => "Linux VST3 scanner",
            _ => class_id
                .as_ref()
                .and_then(|id| catalog.get(id).copied())
                .unwrap_or_else(|| {
                    mode.checked_sub(2)
                        .and_then(|i| process.args.get(i))
                        .map(|value| basename(value).trim_end_matches(".vst3"))
                        .unwrap_or("VST3")
                }),
        };
        rows.push(Row {
            kind,
            class_id,
            process: Worker {
                name: name.into(),
                pid: Some(process.pid),
                activity: process_activity(process),
                ram_bytes: processes.memory(memory_pid, windows),
            },
        });
    }

    for process in processes.entries.values().filter(|p| p.state != b'Z') {
        let preview = || {
            processes
                .ancestors(process.pid)
                .any(Process::is_preview_launcher)
        };
        let name = match process.name.as_str() {
            API if process.pid == audio_api => "Control API",
            API if preview() => "Preview API",
            ENGINE if engine.is_some_and(|engine| process.pid == engine.pid) => "Audio engine",
            "jackd" | "jackdbus"
                if processes.ancestors(process.pid).any(|p| p.pid == audio_api) =>
            {
                "JACK"
            }
            "Xvfb"
                if preview()
                    && !processes
                        .ancestors(process.pid)
                        .any(Process::is_wine_launcher) =>
            {
                "Preview display"
            }
            _ => continue,
        };
        rows.push(Row {
            kind: Kind::Services,
            class_id: None,
            process: Worker {
                name: name.into(),
                pid: Some(process.pid),
                activity: process_activity(process),
                ram_bytes: processes.memory(process.pid, false),
            },
        });
    }
    reconcile_slots(&mut rows, status);
    rows.sort_by(|a, b| (&a.process.name, a.process.pid).cmp(&(&b.process.name, b.process.pid)));
    let mut groups: Vec<Group> = Kind::ORDER
        .into_iter()
        .map(|kind| Group {
            kind,
            workers: Vec::new(),
        })
        .collect();
    for row in rows {
        if let Some(group) = groups.iter_mut().find(|group| group.kind == row.kind) {
            group.workers.push(row.process);
        }
    }
    groups.retain(|group| group.kind != Kind::Scanners || !group.workers.is_empty());
    groups
}

fn process_activity(process: &Process) -> Activity {
    if matches!(process.state, b'T' | b't') {
        Activity::Paused
    } else {
        Activity::Running
    }
}

fn reconcile_slots(rows: &mut Vec<Row>, status: Option<&Status>) {
    let Some(status) = status else {
        return;
    };
    let Some(rack) = status.effect_rack.as_ref() else {
        return;
    };
    let mut slots: HashMap<_, VecDeque<Slot>> = HashMap::new();
    for (index, slot) in rack.slots.iter().enumerate() {
        let Some(plugin) = status
            .effect_plugins
            .iter()
            .find(|p| p.kind == slot.kind && p.format == "vst3")
        else {
            continue;
        };
        let kind = if plugin.name.ends_with(WINDOWS) {
            Kind::WindowsAudio
        } else {
            Kind::LinuxAudio
        };
        let bypassed = slot.bypass
            || slot.wet == Some(0.0)
            || plugin
                .parameters
                .iter()
                .zip(&slot.parameters)
                .any(|(parameter, value)| parameter.host_bypass && *value != 0.0);
        slots
            .entry(plugin.id.to_ascii_uppercase())
            .or_default()
            .push_back(Slot {
                name: plugin.name.trim_end_matches(WINDOWS).into(),
                kind,
                bypassed,
                unavailable: status.vst3_unavailable_slots.contains(&(index as u32 + 1)),
            });
    }
    for row in rows.iter_mut().filter(|row| row.kind.is_audio()) {
        if let Some(slot) = row
            .class_id
            .as_ref()
            .and_then(|id| slots.get_mut(id))
            .and_then(VecDeque::pop_front)
        {
            if slot.unavailable {
                row.process.activity = Activity::Unavailable;
            } else if slot.bypassed {
                row.process.activity = Activity::Bypassed;
            }
        }
    }
    for slot in slots.into_values().flatten() {
        rows.push(Row {
            kind: slot.kind,
            class_id: None,
            process: Worker {
                name: slot.name,
                pid: None,
                activity: if slot.unavailable {
                    Activity::Unavailable
                } else {
                    Activity::Starting
                },
                ram_bytes: None,
            },
        });
    }
}
