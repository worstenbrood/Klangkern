use std::{collections::HashMap, fs, os::unix::fs::MetadataExt, path::Path};

const PROC: &str = "/proc";
const BYTES_PER_KIB: u64 = 1024;
const MAX_ANCESTORS: usize = 128;
const PREVIEW_LAUNCHER: &str = "start-vst3-editor-preview.sh";
const WINE_LAUNCHER: &str = "run-windows-vst-worker.sh";

pub(super) struct Process {
    pub pid: u32,
    parent: u32,
    pub state: u8,
    pub name: String,
    pub args: Vec<String>,
}

impl Process {
    pub fn is_preview_launcher(&self) -> bool {
        self.has_launcher(PREVIEW_LAUNCHER)
    }

    pub fn is_wine_launcher(&self) -> bool {
        self.has_launcher(WINE_LAUNCHER)
    }

    fn has_launcher(&self, script: &str) -> bool {
        self.args.iter().take(2).any(|arg| basename(arg) == script)
    }

    pub fn mode(&self, flag: &str) -> Option<usize> {
        self.args.iter().position(|arg| arg == flag)
    }

    pub fn is_probe(&self) -> bool {
        matches!(self.name.as_str(), "probe" | "probe.exe")
            || self
                .args
                .first()
                .is_some_and(|arg| basename(arg) == "klangkern-vst3-probe")
    }
}

pub(super) fn basename(value: &str) -> &str {
    value.rsplit(['/', '\\']).next().unwrap_or(value)
}

pub(super) struct Processes {
    pub entries: HashMap<u32, Process>,
}

impl Processes {
    pub fn read() -> std::io::Result<Self> {
        let uid = rustix::process::getuid().as_raw();
        let entries = fs::read_dir(PROC)?
            .filter_map(|entry| read_process(&entry.ok()?.path(), uid))
            .map(|process| (process.pid, process))
            .collect();
        Ok(Self { entries })
    }

    pub fn ancestors(&self, pid: u32) -> impl Iterator<Item = &Process> {
        let mut next = self.entries.get(&pid);
        std::iter::from_fn(move || {
            let process = next?;
            next = self.entries.get(&process.parent);
            Some(process)
        })
        .take(MAX_ANCESTORS)
    }

    pub fn parent(&self, pid: u32) -> Option<&Process> {
        self.entries.get(&self.entries.get(&pid)?.parent)
    }

    pub fn memory(&self, pid: u32, include_children: bool) -> Option<u64> {
        if !include_children {
            return read_pss(pid);
        }
        self.entries
            .keys()
            .copied()
            .filter(|&child| self.ancestors(child).any(|process| process.pid == pid))
            .filter_map(read_pss)
            .reduce(u64::saturating_add)
    }
}

fn read_process(path: &Path, uid: u32) -> Option<Process> {
    let pid = path.file_name()?.to_str()?.parse().ok()?;
    if path.metadata().ok()?.uid() != uid {
        return None;
    }
    let stat = fs::read_to_string(path.join("stat")).ok()?;
    let (_, tail) = stat.split_once('(')?;
    let (name, fields) = tail.rsplit_once(") ")?;
    let mut fields = fields.split_whitespace();
    let state = *fields.next()?.as_bytes().first()?;
    let parent = fields.next()?.parse().ok()?;
    let command = fs::read(path.join("cmdline")).ok()?;
    let args = command
        .split(|&byte| byte == 0)
        .filter(|value| !value.is_empty())
        .map(|value| String::from_utf8_lossy(value).into_owned())
        .collect();
    Some(Process {
        pid,
        parent,
        state,
        name: name.into(),
        args,
    })
}

fn read_pss(pid: u32) -> Option<u64> {
    let contents = fs::read_to_string(format!("{PROC}/{pid}/smaps_rollup")).ok()?;
    parse_pss(&contents)
}

fn parse_pss(contents: &str) -> Option<u64> {
    let value = contents
        .lines()
        .find_map(|line| line.strip_prefix("Pss:"))?;
    let mut fields = value.split_whitespace();
    let kib = fields.next()?.parse::<u64>().ok()?;
    (fields.next() == Some("kB")).then_some(kib.checked_mul(BYTES_PER_KIB)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_proportional_resident_memory_without_counting_swap_or_rss() {
        assert_eq!(
            parse_pss("Rss: 100 kB\nPss: 24 kB\nSwapPss: 8 kB"),
            Some(24 * 1024)
        );
        assert_eq!(parse_pss("Rss: 100 kB\nSwapPss: 8 kB"), None);
    }
}
