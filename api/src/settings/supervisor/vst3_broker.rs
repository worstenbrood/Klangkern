use super::deferred_vst3::{Launch, supervise};
use std::{
    collections::HashMap, io, os::unix::fs::DirBuilderExt, path::PathBuf, sync::{Arc, RwLock},
    time::Duration,
};
use tokio::{
    io::AsyncReadExt, net::UnixListener, sync::{Semaphore, oneshot},
    task::{JoinHandle, JoinSet}, time::timeout,
};
use uuid::Uuid;

pub(super) const WORKER_SOCKET_ENV: &str = "KLANGKERN_VST3_WORKER_SOCKET";
pub(super) const INSTANCES: usize = 8;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
const RELEASE_TIMEOUT: Duration = Duration::from_secs(4);
type Catalog = HashMap<u32, (Launch, Arc<Semaphore>)>;

pub(super) struct Broker {
    pub path: PathBuf,
    shutdown: oneshot::Sender<()>,
    task: JoinHandle<()>,
    catalog: Arc<RwLock<Catalog>>,
}

impl Broker {
    pub fn start(launches: HashMap<u32, Launch>) -> io::Result<Self> {
        let directory = std::env::temp_dir().join(format!("kk-vst-{}", Uuid::new_v4()));
        std::fs::DirBuilder::new().mode(0o700).create(&directory)?;
        let path = directory.join("worker.sock");
        let listener = match UnixListener::bind(&path) {
            Ok(listener) => listener,
            Err(error) => {
                let _ = std::fs::remove_dir(&directory);
                return Err(error);
            }
        };
        let (shutdown, mut closing) = oneshot::channel();
        let catalog = Arc::new(RwLock::new(launches.into_iter()
            .map(|(kind, launch)| (kind, (launch, Arc::new(Semaphore::new(INSTANCES)))))
            .collect::<Catalog>()));
        let worker_catalog = catalog.clone();
        let socket = path.clone();
        let task = tokio::spawn(async move {
            let mut workers = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = &mut closing => break,
                    _ = workers.join_next(), if !workers.is_empty() => {},
                    result = listener.accept() => match result {
                        Ok((mut stream, _)) => {
                            let catalog = worker_catalog.clone();
                            workers.spawn(async move {
                                let Ok(Ok(kind)) = timeout(REQUEST_TIMEOUT, stream.read_u32()).await else { return };
                                let entry = catalog.read().unwrap().get(&kind).cloned();
                                let Some((launch, capacity)) = entry else { return };
                                let Ok(Ok(_permit)) = timeout(RELEASE_TIMEOUT, capacity.acquire()).await else { return };
                                let (requests, responses) = stream.into_split();
                                if let Err(error) = supervise(launch, requests, responses).await
                                    && !matches!(error.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof | io::ErrorKind::ConnectionReset)
                                {
                                    eprintln!("VST3 transport: {error}");
                                }
                            });
                        }
                        Err(error) => {
                            eprintln!("VST3 worker broker: {error}");
                            break;
                        }
                    }
                }
            }
            drop(listener);
            let _ = tokio::fs::remove_file(socket).await;
            let _ = tokio::fs::remove_dir(directory).await;
            while workers.join_next().await.is_some() {}
        });
        Ok(Self { path, shutdown, task, catalog })
    }

    pub fn stage(&self, launches: &HashMap<u32, Launch>) {
        let mut catalog = self.catalog.write().unwrap();
        for (&kind, launch) in launches {
            catalog.entry(kind).or_insert_with(|| (launch.clone(), Arc::new(Semaphore::new(INSTANCES))));
        }
    }

    pub fn replace(&self, launches: &HashMap<u32, Launch>) {
        let mut catalog = self.catalog.write().unwrap();
        catalog.retain(|kind, _| launches.contains_key(kind));
        for (&kind, launch) in launches {
            if let Some((current, _)) = catalog.get_mut(&kind) {
                *current = launch.clone();
            } else {
                catalog.insert(kind, (launch.clone(), Arc::new(Semaphore::new(INSTANCES))));
            }
        }
    }

    pub async fn stop(self) {
        let _ = self.shutdown.send(());
        let _ = self.task.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Stdio, sync::atomic::{AtomicUsize, Ordering}};
    use tokio::{io::AsyncWriteExt, net::UnixStream, process::Command};

    #[tokio::test]
    async fn transport_is_created_only_for_a_catalog_connection_and_released_on_close() {
        let starts = Arc::new(AtomicUsize::new(0));
        let observed = starts.clone();
        let launch = Launch {
            retry_windows_with_display: false,
            command: Arc::new(move || {
                observed.fetch_add(1, Ordering::Relaxed);
                let mut command = Command::new("bash");
                command.args(["-c", "printf '\\x35\\x56\\x4b\\x4b'; read -r line"])
                    .stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true);
                Ok(command)
            }),
        };
        let broker = Broker::start(HashMap::from([(42, launch)])).unwrap();
        let mut bad = UnixStream::connect(&broker.path).await.unwrap();
        bad.write_u32(99).await.unwrap();
        assert_eq!(bad.read(&mut [0]).await.unwrap(), 0);
        let mut stream = UnixStream::connect(&broker.path).await.unwrap();
        stream.write_u32(42).await.unwrap();
        let mut ready = [0; size_of::<u32>()];
        stream.read_exact(&mut ready).await.unwrap();
        assert_eq!(u32::from_ne_bytes(ready), 0x4b4b5636);
        assert_eq!(starts.load(Ordering::Relaxed), 0);
        let activate = [0u8; 4 + 4 * crate::engine::limits::MAX_EFFECT_PARAMETERS];
        stream.write_all(&activate).await.unwrap();
        timeout(Duration::from_secs(2), async {
            while starts.load(Ordering::Relaxed) == 0 { tokio::task::yield_now().await; }
        }).await.unwrap();
        drop(stream);
        let path = broker.path.clone();
        timeout(Duration::from_secs(2), broker.stop()).await.unwrap();
        assert!(!path.exists());
    }
}
