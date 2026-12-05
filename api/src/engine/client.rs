use super::wire::{ChannelUpdate, Rack, Reply, Status, StatusQuery, reply, request};
use std::path::PathBuf;

#[derive(Clone)]
pub struct Engine(pub PathBuf);

impl Engine {
    pub async fn status(&self) -> Option<Status> {
        match self
            .send(request::Operation::Status(StatusQuery {}))
            .await?
            .result?
        {
            reply::Result::Status(status) => Some(status),
            _ => None,
        }
    }

    pub async fn update(&self, update: ChannelUpdate) -> Option<Reply> {
        self.send(request::Operation::Channel(update)).await
    }

    pub async fn rack(&self, rack: Rack) -> Option<Reply> {
        self.send(request::Operation::Rack(rack)).await
    }

    #[cfg(target_os = "linux")]
    pub async fn vst3_catalog(&self, plugins: Vec<super::wire::Plugin>) -> Option<Reply> {
        self.send(request::Operation::Vst3Catalog(super::wire::Vst3CatalogUpdate { plugins })).await
    }

    #[cfg(unix)]
    async fn send(&self, operation: request::Operation) -> Option<Reply> {
        use prost::Message;
        use std::time::Duration;
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::UnixStream,
            time::timeout,
        };

        const MAX_FRAME: usize = 256 * 1024;
        const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
        let request = super::wire::Request {
            operation: Some(operation),
        };
        let size = request.encoded_len();
        if size == 0 || size > MAX_FRAME {
            return None;
        }
        let mut frame = Vec::with_capacity(size + std::mem::size_of::<u32>());
        frame.extend_from_slice(&(size as u32).to_be_bytes());
        request.encode(&mut frame).ok()?;
        timeout(REQUEST_TIMEOUT, async {
            let mut socket = UnixStream::connect(&self.0).await.ok()?;
            socket.write_all(&frame).await.ok()?;
            let size = socket.read_u32().await.ok()? as usize;
            if size == 0 || size > MAX_FRAME {
                return None;
            }
            let mut bytes = vec![0; size];
            socket.read_exact(&mut bytes).await.ok()?;
            Reply::decode(bytes.as_slice()).ok()
        })
        .await
        .ok()
        .flatten()
    }

    #[cfg(not(unix))]
    async fn send(&self, _: request::Operation) -> Option<Reply> {
        let _ = &self.0;
        None
    }
}
