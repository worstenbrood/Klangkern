use super::process;
use crate::engine::limits::MAX_EFFECT_PARAMETERS;
use std::{io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{Semaphore, oneshot},
    task::JoinHandle,
    time::timeout,
};
#[cfg(test)]
use {std::os::fd::OwnedFd, tokio::net::unix::pipe};

// Keep in sync with engine/vst3/protocol/block_protocol.hpp.
const READY: u32 = 0x4b4b5635;
const READY_WITH_LATENCY: u32 = 0x4b4b5637;
const DEFERRED_READY: u32 = 0x4b4b5636;
const ACTIVATE: u32 = 0;
const DEACTIVATE: u32 = u32::MAX;
const PENDING: u32 = 0;
const PROCESSED: u32 = 1;
const FAILED: u32 = 2;
const PROCESSED_WITH_LATENCY: u32 = 3;
const MAX_PLUGIN_LATENCY: u32 = 16384;
const MAX_FRAMES: usize = 2048;
const CHANNELS: usize = 2;
const SAMPLE_BYTES: usize = size_of::<f32>();
const HEADER_BYTES: usize = size_of::<u32>() + MAX_EFFECT_PARAMETERS * SAMPLE_BYTES;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const EXCHANGE_TIMEOUT: Duration = Duration::from_millis(125);
const MAX_CONCURRENT_STARTUPS: usize = 2;
pub(super) const WINDOWS_LEGACY_STREAM_ENV: &str = "KLANGKERN_WINDOWS_VST_LEGACY_STREAM";
static STARTUP_SLOTS: Semaphore = Semaphore::const_new(MAX_CONCURRENT_STARTUPS);

#[derive(Clone)]
pub(super) struct Launch {
    pub command: Arc<dyn Fn() -> io::Result<Command> + Send + Sync>,
    pub retry_windows_with_display: bool,
}

#[cfg(test)]
pub(super) struct DeferredWorker {
    pub engine_pipes: Option<[OwnedFd; 2]>,
    pub task: JoinHandle<()>,
}

#[cfg(test)]
impl DeferredWorker {
    pub(super) fn new(
        retry_windows_with_display: bool,
        command: impl Fn() -> io::Result<Command> + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let (engine_input, requests) = pipe::pipe()?;
        let (responses, engine_output) = pipe::pipe()?;
        let engine_pipes = Some([
            engine_input.into_nonblocking_fd()?,
            engine_output.into_nonblocking_fd()?,
        ]);
        let task = tokio::spawn(async move {
            let launch = Launch {
                command: Arc::new(command),
                retry_windows_with_display,
            };
            if let Err(error) = supervise(launch, requests, responses).await
                && !matches!(
                    error.kind(),
                    io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof
                )
            {
                eprintln!("VST3 transport: {error}");
            }
        });
        Ok(Self { engine_pipes, task })
    }
}

struct AudioWorker {
    child: Child,
    input: ChildStdin,
    output: ChildStdout,
    reports_latency: bool,
}

impl AudioWorker {
    async fn start(mut child: Child, cancel: &mut oneshot::Receiver<()>) -> io::Result<Self> {
        let input = child.stdin.take().expect("piped worker stdin");
        let mut output = child.stdout.take().expect("piped worker stdout");
        let handshake = timeout(STARTUP_TIMEOUT, async {
            let mut hello = [0; size_of::<u32>()];
            output.read_exact(&mut hello).await?;
            match u32::from_ne_bytes(hello) {
                READY => Ok(false),
                READY_WITH_LATENCY => Ok(true),
                _ => Err(io::Error::other("Invalid VST3 handshake")),
            }
        });
        let ready = tokio::select! {
            biased;
            _ = cancel => Err(io::Error::from(io::ErrorKind::Interrupted)),
            ready = handshake => ready.unwrap_or_else(|_| Err(io::Error::other("VST3 startup timed out"))),
        };
        match ready {
            Ok(reports_latency) => Ok(Self {
                child,
                input,
                output,
                reports_latency,
            }),
            Err(error) => {
                process::stop(&mut child).await;
                Err(error)
            }
        }
    }

    async fn exchange(&mut self, header: &[u8], audio: &mut [u8]) -> io::Result<Option<u32>> {
        timeout(EXCHANGE_TIMEOUT, async {
            self.input.write_all(header).await?;
            self.input.write_all(audio).await?;
            let latency = if self.reports_latency {
                let mut bytes = [0; size_of::<u32>()];
                self.output.read_exact(&mut bytes).await?;
                let samples = u32::from_ne_bytes(bytes);
                if samples > MAX_PLUGIN_LATENCY {
                    return Err(io::Error::other("VST3 latency exceeds the host limit"));
                }
                Some(samples)
            } else {
                None
            };
            self.output.read_exact(audio).await?;
            Ok(latency)
        })
        .await
        .map_err(|_| io::Error::other("VST3 block timed out"))?
    }
}

struct Startup {
    cancel: oneshot::Sender<()>,
    task: JoinHandle<io::Result<AudioWorker>>,
}

#[derive(Default)]
struct Lifecycle {
    starting: Option<Startup>,
    worker: Option<AudioWorker>,
    stopping: Option<JoinHandle<()>>,
    failed: bool,
}

impl Lifecycle {
    fn activate(&mut self, command: Launch) {
        self.failed = false;
        if self.worker.is_some() || self.starting.is_some() {
            return;
        }
        let stopping = self.stopping.take();
        let (cancel, mut canceled) = oneshot::channel();
        let task = tokio::spawn(async move {
            if let Some(stopping) = stopping {
                let _ = stopping.await;
            }
            if !matches!(
                canceled.try_recv(),
                Err(oneshot::error::TryRecvError::Empty)
            ) {
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let _slot = tokio::select! {
                biased;
                _ = &mut canceled => return Err(io::Error::from(io::ErrorKind::Interrupted)),
                permit = STARTUP_SLOTS.acquire() => permit.expect("startup semaphore stays open"),
            };
            let result = AudioWorker::start((command.command)()?.spawn()?, &mut canceled).await;
            if command.retry_windows_with_display
                && let Err(error) = &result
                && error.kind() != io::ErrorKind::Interrupted
                && matches!(canceled.try_recv(), Err(oneshot::error::TryRecvError::Empty))
            {
                eprintln!("Windows VST3 headless startup failed, retrying with Xvfb: {error}");
                let child = (command.command)()?
                    .env(WINDOWS_LEGACY_STREAM_ENV, "1")
                    .spawn()?;
                return AudioWorker::start(child, &mut canceled).await;
            }
            result
        });
        self.starting = Some(Startup { cancel, task });
    }

    async fn process(&mut self, header: &[u8], audio: &mut [u8]) -> (u32, Option<u32>) {
        if self
            .starting
            .as_ref()
            .is_some_and(|start| start.task.is_finished())
        {
            let Startup { cancel, task } = self.starting.take().unwrap();
            let result = task.await;
            drop(cancel);
            match result {
                Ok(Ok(worker)) => self.worker = Some(worker),
                Ok(Err(error)) => {
                    self.failed = true;
                    eprintln!("Could not initialize VST3: {error}");
                }
                Err(error) => {
                    self.failed = true;
                    eprintln!("VST3 startup task: {error}");
                }
            }
        }
        if let Some(worker) = self.worker.as_mut() {
            match worker.exchange(header, audio).await {
                Ok(Some(samples)) => return (PROCESSED_WITH_LATENCY, Some(samples)),
                Ok(None) => return (PROCESSED, None),
                Err(error) => {
                    self.failed = true;
                    eprintln!("VST3 DSP: {error}");
                    self.release_worker();
                }
            }
        }
        (if self.failed { FAILED } else { PENDING }, None)
    }

    fn release_worker(&mut self) {
        if let Some(mut worker) = self.worker.take() {
            self.stopping = Some(tokio::spawn(async move {
                process::stop(&mut worker.child).await
            }));
        }
    }

    fn deactivate(&mut self) {
        if let Some(starting) = self.starting.take() {
            let _ = starting.cancel.send(());
            self.stopping = Some(tokio::spawn(async move {
                if let Ok(Ok(mut worker)) = starting.task.await {
                    process::stop(&mut worker.child).await;
                }
            }));
        }
        self.release_worker();
        self.failed = false;
    }
}

pub(super) async fn supervise(
    command: Launch,
    mut requests: impl AsyncRead + Unpin,
    mut responses: impl AsyncWrite + Unpin,
) -> io::Result<()> {
    responses.write_all(&DEFERRED_READY.to_ne_bytes()).await?;
    let mut lifecycle = Lifecycle::default();
    let mut assigned = false;
    let mut header = [0; HEADER_BYTES];
    let mut audio = vec![0; MAX_FRAMES * CHANNELS * SAMPLE_BYTES];
    let outcome = async {
        loop {
            requests.read_exact(&mut header).await?;
            let frames = u32::from_ne_bytes(header[..size_of::<u32>()].try_into().unwrap());
            match frames {
                ACTIVATE => {
                    assigned = true;
                    lifecycle.activate(command.clone());
                }
                DEACTIVATE => {
                    assigned = false;
                    lifecycle.deactivate();
                }
                frames if frames as usize <= MAX_FRAMES => {
                    let audio = &mut audio[..frames as usize * CHANNELS * SAMPLE_BYTES];
                    requests.read_exact(audio).await?;
                    let (status, latency) = if assigned {
                        lifecycle.process(&header, audio).await
                    } else {
                        (PENDING, None)
                    };
                    responses.write_all(&status.to_ne_bytes()).await?;
                    if let Some(samples) = latency {
                        responses.write_all(&samples.to_ne_bytes()).await?;
                    }
                    if status == PROCESSED || status == PROCESSED_WITH_LATENCY {
                        responses.write_all(audio).await?;
                    }
                }
                _ => return Err(io::Error::other("Invalid VST3 block size")),
            }
        }
    }
    .await;
    lifecycle.deactivate();
    if let Some(stopping) = lifecycle.stopping.take() {
        let _ = stopping.await;
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, process::Stdio};
    use tokio::time::sleep;

    async fn request(sender: &mut pipe::Sender, frames: u32) {
        let mut header = [0; HEADER_BYTES];
        header[..size_of::<u32>()].copy_from_slice(&frames.to_ne_bytes());
        sender.write_all(&header).await.unwrap();
    }

    async fn word(receiver: &mut pipe::Receiver) -> u32 {
        let mut result = [0; size_of::<u32>()];
        receiver.read_exact(&mut result).await.unwrap();
        u32::from_ne_bytes(result)
    }

    #[tokio::test]
    async fn windows_worker_retries_a_failed_headless_handshake_with_display() {
        let launch = Launch {
            retry_windows_with_display: true,
            command: Arc::new(|| {
                let mut command = Command::new("bash");
                command
                    .args([
                        "-c",
                        "test \"${KLANGKERN_WINDOWS_VST_LEGACY_STREAM:-0}\" = 1 || exit 1; \
                         printf '\\x35\\x56\\x4b\\x4b'; read -r line",
                    ])
                    .env_remove(WINDOWS_LEGACY_STREAM_ENV)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .kill_on_drop(true);
                Ok(command)
            }),
        };
        let mut lifecycle = Lifecycle::default();
        lifecycle.activate(launch);
        let start = lifecycle.starting.take().unwrap();
        let mut worker = timeout(Duration::from_secs(5), start.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        process::stop(&mut worker.child).await;
    }

    #[tokio::test]
    async fn worker_process_starts_on_assignment_and_stops_on_removal() {
        let marker =
            std::env::temp_dir().join(format!("klangkern-worker-{}", uuid::Uuid::new_v4()));
        let target = marker.clone();
        let mut worker = DeferredWorker::new(false, move || {
            let mut command = Command::new("bash");
            command
                .args([
                    "-c",
                    "echo $$ > \"$1\"; printf '\\x35\\x56\\x4b\\x4b'; \
                while [[ $(head -c \"$2\" | wc -c) == \"$2\" ]]; do head -c 8; done",
                    "deferred-vst3",
                ])
                .arg(&target)
                .arg(HEADER_BYTES.to_string())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .kill_on_drop(true);
            Ok(command)
        })
        .unwrap();
        let [input, output] = worker.engine_pipes.take().unwrap();
        let mut input = pipe::Sender::from_owned_fd(input).unwrap();
        let mut output = pipe::Receiver::from_owned_fd(output).unwrap();
        timeout(Duration::from_secs(5), async {
            assert_eq!(word(&mut output).await, DEFERRED_READY);
            request(&mut input, 1).await;
            input.write_all(&[0; 8]).await.unwrap();
            assert_eq!(word(&mut output).await, PENDING);
            assert!(!marker.exists());
            request(&mut input, ACTIVATE).await;
            while !marker.exists() {
                sleep(Duration::from_millis(5)).await;
            }
            let pid = loop {
                if let Ok(pid) = fs::read_to_string(&marker).unwrap().trim().parse::<u32>() {
                    break pid;
                }
                sleep(Duration::from_millis(5)).await;
            };
            loop {
                request(&mut input, 1).await;
                input.write_all(&[1; 8]).await.unwrap();
                match word(&mut output).await {
                    PENDING => sleep(Duration::from_millis(5)).await,
                    PROCESSED => break,
                    status => panic!("Unexpected worker status {status}"),
                }
            }
            let mut audio = [0; 8];
            output.read_exact(&mut audio).await.unwrap();
            assert_eq!(audio, [1; 8]);
            request(&mut input, DEACTIVATE).await;
            while std::path::Path::new(&format!("/proc/{pid}")).exists() {
                sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        drop(input);
        worker.task.await.unwrap();
        fs::remove_file(marker).unwrap();
    }
}
