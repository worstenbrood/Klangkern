use serde::Serialize;
use std::time::{Duration, Instant};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const PROC_MEMINFO: &str = "/proc/meminfo";
const BYTES_PER_KIB: u64 = 1024;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    used_bytes: u64,
    total_bytes: u64,
}

#[derive(Default)]
pub(super) struct MemoryUsage {
    last_sample: Option<Instant>,
    usage: Option<Usage>,
}

impl MemoryUsage {
    pub(super) async fn sample(&mut self) -> serde_json::Value {
        if self
            .last_sample
            .is_none_or(|last| last.elapsed() >= SAMPLE_INTERVAL)
        {
            self.last_sample = Some(Instant::now());
            self.usage = tokio::fs::read_to_string(PROC_MEMINFO)
                .await
                .ok()
                .and_then(|contents| parse(&contents));
        }
        serde_json::json!(self.usage)
    }
}

fn parse(contents: &str) -> Option<Usage> {
    let mut total = None;
    let mut available = None;
    for line in contents.lines() {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let target = match name {
            "MemTotal" => &mut total,
            "MemAvailable" => &mut available,
            _ => continue,
        };
        let mut fields = value.split_whitespace();
        let kib = fields.next()?.parse::<u64>().ok()?;
        if fields.next()? != "kB" {
            return None;
        }
        *target = Some(kib.checked_mul(BYTES_PER_KIB)?);
        if total.is_some() && available.is_some() {
            break;
        }
    }
    let total_bytes = total?;
    let used_bytes = total_bytes.checked_sub(available?)?;
    (total_bytes > 0).then_some(Usage {
        total_bytes,
        used_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_accounts_for_reclaimable_memory() {
        let usage = parse("MemTotal: 4096 kB\nMemFree: 512 kB\nMemAvailable: 3072 kB").unwrap();
        assert_eq!(usage.total_bytes, 4 * 1024 * 1024);
        assert_eq!(usage.used_bytes, 1024 * 1024);
        assert!(parse("MemTotal: 4096 kB\nMemFree: 512 kB").is_none());
    }
}
