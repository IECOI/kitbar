use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kitbar_core::transport::IpcClient;
use kitbar_core::{KitbarError, KitbarPaths, Result};
use kitbar_protocol::ipc::{DaemonEvent, DaemonSnapshot};
use serde_json::Value;
use tauri::{AppHandle, Emitter};
use tokio::sync::RwLock;
use tracing::{info, warn};

use crate::tray::update_tray_status;

#[derive(Clone)]
pub struct AppBridgeState {
    pub paths: KitbarPaths,
    pub client: IpcClient,
    pub pinned: Arc<AtomicBool>,
    pub last_snapshot: Arc<RwLock<Option<DaemonSnapshot>>>,
    pub last_blur_at: Arc<Mutex<Option<Instant>>>,
}

impl AppBridgeState {
    pub fn new(paths: KitbarPaths) -> Self {
        let client = IpcClient::new(paths.clone());
        Self {
            paths,
            client,
            pinned: Arc::new(AtomicBool::new(false)),
            last_snapshot: Arc::new(RwLock::new(None)),
            last_blur_at: Arc::new(Mutex::new(None)),
        }
    }

    pub fn is_pinned(&self) -> bool {
        self.pinned.load(Ordering::Relaxed)
    }

    pub fn set_pinned(&self, pinned: bool) {
        self.pinned.store(pinned, Ordering::Relaxed);
    }

    pub fn mark_blurred(&self) {
        if let Ok(mut guard) = self.last_blur_at.lock() {
            *guard = Some(Instant::now());
        }
    }

    pub fn was_recently_blurred(&self, within: Duration) -> bool {
        self.last_blur_at
            .lock()
            .ok()
            .and_then(|g| *g)
            .map(|t| t.elapsed() <= within)
            .unwrap_or(false)
    }
}

pub async fn ensure_daemon_running(paths: &KitbarPaths) -> Result<()> {
    let client = IpcClient::new(paths.clone());
    match client.hello().await {
        Ok(hello) => {
            let expected_ver = env!("CARGO_PKG_VERSION");
            let allow_mismatch = std::env::var("KITBAR_ALLOW_DAEMON_VERSION_MISMATCH").is_ok();
            if hello.daemon_version != expected_ver && !allow_mismatch {
                warn!(
                    daemon_version = %hello.daemon_version,
                    client_version = %expected_ver,
                    "检测到 kitbard 版本与客户端不一致，正在重启替换守护进程..."
                );
                let _ = tokio::time::timeout(
                    Duration::from_secs(3),
                    client.call_raw("shutdown_daemon", Value::Null),
                )
                .await;
                for _ in 0..15 {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if client.hello().await.is_err() {
                        break;
                    }
                }
            } else {
                info!(
                    daemon_version = %hello.daemon_version,
                    protocol = hello.protocol_version,
                    "已连接到现有 kitbard 守护进程"
                );
                return Ok(());
            }
        }
        Err(KitbarError::ProtocolMismatch { expected, actual }) => {
            warn!(expected, actual, "检测到旧版本 kitbard 协议不匹配，尝试重启替换...");
            let _ = client.call_raw("shutdown_daemon", Value::Null).await;
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
        Err(_) => {}
    }

    spawn_kitbard_detached()?;

    for _ in 0..25 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        if client.hello().await.is_ok() {
            info!("kitbard 已就绪并完成协议握手");
            return Ok(());
        }
    }

    Err(KitbarError::Ipc(
        "启动后台守护进程 kitbard 超时（>5s），请查看 ~/.kitbar/logs/kitbard.log".into(),
    ))
}

fn spawn_kitbard_detached() -> Result<()> {
    let bin = resolve_kitbard_binary();
    info!(bin = %bin.display(), "正在拉起后台守护进程 kitbard");

    let mut cmd = std::process::Command::new(&bin);
    cmd.arg("--foreground")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
    }

    cmd.spawn()
        .map_err(|e| KitbarError::Process(format!("无法启动 {} : {e}", bin.display())))?;
    Ok(())
}

fn resolve_kitbard_binary() -> PathBuf {
    if let Ok(explicit) = std::env::var("KITBAR_DAEMON_BIN") {
        let p = PathBuf::from(explicit.trim());
        if p.exists() {
            return p;
        }
    }

    let bin_name = if cfg!(windows) {
        "kitbard.exe"
    } else {
        "kitbard"
    };

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(bin_name);
            if sibling.exists() {
                return sibling;
            }
            // In `cargo tauri dev`, binary is inside `target/debug/`
            let dev_candidate = dir.join(bin_name);
            if dev_candidate.exists() {
                return dev_candidate;
            }
        }
    }

    let workspace_target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../target/debug")
        .join(bin_name);
    if workspace_target.exists() {
        return workspace_target;
    }

    PathBuf::from(bin_name)
}

pub fn spawn_event_listener(app: AppHandle, state: AppBridgeState) {
    tauri::async_runtime::spawn(async move {
        let mut backoff_ms = 500u64;

        loop {
            if let Err(err) = ensure_daemon_running(&state.paths).await {
                warn!(error = %err, "等待 kitbard 就绪中...");
                tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
                backoff_ms = (backoff_ms * 2).min(5_000);
                continue;
            }

            if let Ok(snap) = state
                .client
                .call::<DaemonSnapshot>("get_snapshot", Value::Null)
                .await
            {
                *state.last_snapshot.write().await = Some(snap.clone());
                update_tray_status(&app, &snap);
                let _ = app.emit("kitbar://snapshot", &snap);
            }

            match state.client.subscribe_events().await {
                Ok(mut sub) => {
                    backoff_ms = 500;
                    while let Ok(Some(ev)) = sub.next_event().await {
                        match ev {
                            DaemonEvent::SnapshotUpdated(snap) => {
                                *state.last_snapshot.write().await = Some(snap.clone());
                                update_tray_status(&app, &snap);
                                let _ = app.emit("kitbar://snapshot", &snap);
                            }
                            DaemonEvent::BootstrapProgress(prog) => {
                                let _ = app.emit("kitbar://bootstrap", &prog);
                            }
                            DaemonEvent::LogLine { system_id, line } => {
                                let _ = app.emit(
                                    "kitbar://log",
                                    serde_json::json!({ "systemId": system_id, "line": line }),
                                );
                            }
                        }
                    }
                }
                Err(err) => {
                    warn!(error = %err, "事件流连接断开，准备重连");
                }
            }

            tokio::time::sleep(Duration::from_millis(backoff_ms)).await;
            backoff_ms = (backoff_ms * 2).min(5_000);
        }
    });
}
