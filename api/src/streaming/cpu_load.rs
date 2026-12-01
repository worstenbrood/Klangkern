use std::time::{Duration, Instant};

const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
const PERCENT_SCALE: f64 = 100.0;
const PROC_STAT_PATH: &str = "/proc/stat";
const CPU_LINE_PREFIX: &str = "cpu";
const CPU_COUNTER_COUNT: usize = 8;
const IDLE_INDEX: usize = 3;
const IOWAIT_INDEX: usize = 4;

#[derive(Default)]
pub(super) struct CpuLoad {
    last_attempt: Option<Instant>,
    previous: Option<(u64, u64)>,
    load: Option<f64>,
}

impl CpuLoad {
    pub(super) async fn sample(&mut self) -> Option<f64> {
        if self
            .last_attempt
            .is_some_and(|last| last.elapsed() < SAMPLE_INTERVAL)
        {
            return self.load;
        }
        self.last_attempt = Some(Instant::now());
        let next = read_counters().await;
        self.load = match (self.previous, next) {
            (Some((total, idle)), Some((next_total, next_idle)))
                if next_total > total && next_idle >= idle =>
            {
                let elapsed = next_total - total;
                Some(
                    PERCENT_SCALE * (elapsed - (next_idle - idle).min(elapsed)) as f64
                        / elapsed as f64,
                )
            }
            _ => None,
        };
        self.previous = next;
        self.load
    }
}

async fn read_counters() -> Option<(u64, u64)> {
    let file = tokio::fs::read_to_string(PROC_STAT_PATH).await.ok()?;
    let mut counters = file.lines().next()?.split_whitespace();
    if counters.next()? != CPU_LINE_PREFIX {
        return None;
    }
    let values: Vec<u64> = counters
        .take(CPU_COUNTER_COUNT)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    if values.len() != CPU_COUNTER_COUNT {
        return None;
    }
    Some((
        values.iter().sum(),
        values[IDLE_INDEX] + values[IOWAIT_INDEX],
    ))
}
