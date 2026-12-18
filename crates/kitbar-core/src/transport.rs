use std::pin::Pin;
use std::task::{Context, Poll};

use kitbar_protocol::ipc::{DaemonEvent, HelloResponse, RpcRequest, RpcResponse};
use kitbar_protocol::PROTOCOL_VERSION;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};

use crate::error::{KitbarError, Result};
use crate::paths::KitbarPaths;

pub trait AsyncIpcStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncIpcStream for T {}

pub type BoxedIpcStream = Box<dyn AsyncIpcStream>;

pub struct LocalIpcListener {
    #[allow(dead_code)]
    endpoint: String,
    #[cfg(unix)]
    inner: tokio::net::UnixListener,
    #[cfg(windows)]
    next_server: tokio::net::windows::named_pipe::NamedPipeServer,
}

impl LocalIpcListener {
    pub fn bind(paths: &KitbarPaths) -> Result<Self> {
        let endpoint = paths.ipc_endpoint();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let sock_path = std::path::Path::new(&endpoint);
            if sock_path.exists() {
                let _ = std::fs::remove_file(sock_path);
            }
            let inner = tokio::net::UnixListener::bind(sock_path)
                .map_err(|e| KitbarError::Ipc(format!("绑定 Unix Socket 失败 ({endpoint}): {e}")))?;
            let _ = std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600));
            return Ok(Self { endpoint, inner });
        }

        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ServerOptions;
            let next_server = ServerOptions::new()
                .first_pipe_instance(true)
                .create(&endpoint)
                .map_err(|e| KitbarError::Ipc(format!("创建 Named Pipe 失败 ({endpoint}): {e}")))?;
            return Ok(Self {
                endpoint,
                next_server,
            });
        }
    }

    pub async fn accept(&mut self) -> Result<BoxedIpcStream> {
        #[cfg(unix)]
        {
            let (stream, _) = self
                .inner
                .accept()
                .await
                .map_err(|e| KitbarError::Ipc(format!("accept 失败: {e}")))?;
            return Ok(Box::new(stream));
        }

        #[cfg(windows)]
        {
            use tokio::net::windows::named_pipe::ServerOptions;
            self.next_server
                .connect()
                .await
                .map_err(|e| KitbarError::Ipc(format!("Named Pipe connect 失败: {e}")))?;
            let replacement = ServerOptions::new()
                .create(&self.endpoint)
                .map_err(|e| KitbarError::Ipc(format!("创建下一个 Named Pipe 实例失败: {e}")))?;
            let connected = std::mem::replace(&mut self.next_server, replacement);
            return Ok(Box::new(connected));
        }
    }
}

pub async fn connect_local_ipc(paths: &KitbarPaths) -> Result<BoxedIpcStream> {
    let endpoint = paths.ipc_endpoint();

    #[cfg(unix)]
    {
        let stream = tokio::net::UnixStream::connect(&endpoint)
            .await
            .map_err(|e| KitbarError::Ipc(format!("连接 {endpoint} 失败: {e}")))?;
        return Ok(Box::new(stream));
    }

    #[cfg(windows)]
    {
        use tokio::net::windows::named_pipe::ClientOptions;
        const ERROR_PIPE_BUSY: i32 = 231;
        let mut attempts = 0u32;
        loop {
            match ClientOptions::new().open(&endpoint) {
                Ok(client) => return Ok(Box::new(client)),
                Err(e) if e.raw_os_error() == Some(ERROR_PIPE_BUSY) && attempts < 20 => {
                    attempts += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
                Err(e) => {
                    return Err(KitbarError::Ipc(format!("连接 {endpoint} 失败: {e}")));
                }
            }
        }
    }
}

pub struct SplitIpcRead(tokio::io::ReadHalf<BoxedIpcStream>);
pub struct SplitIpcWrite(tokio::io::WriteHalf<BoxedIpcStream>);

impl AsyncRead for SplitIpcRead {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for SplitIpcWrite {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

pub fn split_ipc(stream: BoxedIpcStream) -> (SplitIpcRead, SplitIpcWrite) {
    let (r, w) = tokio::io::split(stream);
    (SplitIpcRead(r), SplitIpcWrite(w))
}

#[derive(Debug, Clone)]
pub struct IpcClient {
    paths: KitbarPaths,
}

impl IpcClient {
    pub fn new(paths: KitbarPaths) -> Self {
        Self { paths }
    }

    pub async fn call_raw(&self, method: &str, params: Value) -> Result<Value> {
        let stream = connect_local_ipc(&self.paths).await?;
        let (read, mut write) = split_ipc(stream);
        let req = RpcRequest {
            id: 1,
            method: method.to_string(),
            params,
        };
        let mut line =
            serde_json::to_string(&req).map_err(|e| KitbarError::Codec(e.to_string()))?;
        line.push('\n');
        write
            .write_all(line.as_bytes())
            .await
            .map_err(|e| KitbarError::Ipc(e.to_string()))?;
        write
            .flush()
            .await
            .map_err(|e| KitbarError::Ipc(e.to_string()))?;

        let mut reader = BufReader::new(read);
        let mut resp_line = String::new();
        let bytes = reader
            .read_line(&mut resp_line)
            .await
            .map_err(|e| KitbarError::Ipc(e.to_string()))?;
        if bytes == 0 {
            return Err(KitbarError::Ipc("守护进程提前关闭了连接".into()));
        }

        let resp: RpcResponse = serde_json::from_str(&resp_line)
            .map_err(|e| KitbarError::Codec(format!("解析 IPC 响应失败: {e}")))?;
        if let Some(err) = resp.error {
            let msg = match err.hint {
                Some(hint) => format!("{}（建议: {hint}）", err.message),
                None => err.message,
            };
            return Err(KitbarError::Ipc(msg));
        }
        Ok(resp.result.unwrap_or(Value::Null))
    }

    pub async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T> {
        let val = self.call_raw(method, params).await?;
        serde_json::from_value::<T>(val)
            .map_err(|e| KitbarError::Codec(format!("反序列化 {method} 结果失败: {e}")))
    }

    pub async fn hello(&self) -> Result<HelloResponse> {
        let resp: HelloResponse = self.call("hello", Value::Null).await?;
        if resp.protocol_version != PROTOCOL_VERSION {
            return Err(KitbarError::ProtocolMismatch {
                expected: PROTOCOL_VERSION,
                actual: resp.protocol_version,
            });
        }
        Ok(resp)
    }

    pub async fn subscribe_events(&self) -> Result<EventSubscription> {
        let stream = connect_local_ipc(&self.paths).await?;
        let (read, mut write) = split_ipc(stream);
        let req = RpcRequest {
            id: 1,
            method: "subscribe".to_string(),
            params: Value::Null,
        };
        let mut line =
            serde_json::to_string(&req).map_err(|e| KitbarError::Codec(e.to_string()))?;
        line.push('\n');
        write
            .write_all(line.as_bytes())
            .await
            .map_err(|e| KitbarError::Ipc(e.to_string()))?;
        write
            .flush()
            .await
            .map_err(|e| KitbarError::Ipc(e.to_string()))?;

        let mut reader = BufReader::new(read);
        let mut ack_line = String::new();
        let bytes = reader
            .read_line(&mut ack_line)
            .await
            .map_err(|e| KitbarError::Ipc(e.to_string()))?;
        if bytes == 0 {
            return Err(KitbarError::Ipc("事件订阅握手失败".into()));
        }
        let ack: RpcResponse = serde_json::from_str(&ack_line)
            .map_err(|e| KitbarError::Codec(format!("解析订阅确认失败: {e}")))?;
        if let Some(err) = ack.error {
            return Err(KitbarError::Ipc(err.message));
        }

        Ok(EventSubscription { reader })
    }
}

pub struct EventSubscription {
    reader: BufReader<SplitIpcRead>,
}

impl EventSubscription {
    pub async fn next_event(&mut self) -> Result<Option<DaemonEvent>> {
        let mut line = String::new();
        let bytes = self
            .reader
            .read_line(&mut line)
            .await
            .map_err(|e| KitbarError::Ipc(e.to_string()))?;
        if bytes == 0 {
            return Ok(None);
        }
        let event: DaemonEvent = serde_json::from_str(&line)
            .map_err(|e| KitbarError::Codec(format!("解析推送事件失败: {e}")))?;
        Ok(Some(event))
    }
}
