use std::fs::OpenOptions;
use std::sync::Arc;

use clap::Parser;
use fs2::FileExt;
use kitbar_core::transport::{split_ipc, BoxedIpcStream, LocalIpcListener};
use kitbar_core::{KitbarEngine, KitbarError, KitbarPaths};
use kitbar_protocol::ipc::{
    HelloResponse, RpcError, RpcRequest, RpcResponse, UpdateSettingsParams,
};
use kitbar_protocol::PROTOCOL_VERSION;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::broadcast::error::RecvError;
use tracing::{error, info, warn};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

#[derive(Debug, Parser)]
#[command(name = "kitbard", about = "Kitbar 无头核心守护进程")]
struct Args {
    #[arg(long, help = "覆盖团队 Registry catalog.json 地址")]
    registry: Option<String>,

    #[arg(long, default_value_t = true, help = "前台运行事件循环")]
    foreground: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SystemIdParam {
    system_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RollbackParam {
    system_id: String,
    version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchBranchParam {
    system_id: String,
    branch: Option<String>,
    apply: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SwitchVersionParam {
    system_id: String,
    version: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadLogsParam {
    system_id: String,
    lines: Option<usize>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixDoctorParam {
    check_id: Option<String>,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let paths = KitbarPaths::resolve()?;
    paths.ensure_base_dirs()?;

    let file_appender = tracing_appender::rolling::daily(paths.daemon_logs_dir(), "kitbard.log");
    let (non_blocking, _guard) = tracing_appender::non_blocking(file_appender);
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,kitbar_core=info,kitbard=info".into()),
        )
        .with(tracing_subscriber::fmt::layer().with_writer(non_blocking).with_ansi(false))
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .init();

    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(paths.lock_file())?;
    if lock_file.try_lock_exclusive().is_err() {
        eprintln!(
            "{}",
            KitbarError::DaemonAlreadyRunning
        );
        std::process::exit(0);
    }

    let mut listener = LocalIpcListener::bind(&paths)?;
    info!(endpoint = %paths.ipc_endpoint(), home = %paths.root.display(), "kitbard 已启动并监听本地 IPC");

    let engine = KitbarEngine::new(paths.clone(), args.registry)?;

    // Run preflight asynchronously so IPC responds immediately during startup.
    let preflight_engine = engine.clone();
    tokio::spawn(async move {
        if let Err(err) = preflight_engine.run_preflight().await {
            warn!(error = %err, "启动自动就绪流水线完成但存在警告");
        }
    });

    let shutdown_notify = engine.shutdown_signal();

    loop {
        tokio::select! {
            accept_res = listener.accept() => {
                match accept_res {
                    Ok(stream) => {
                        let eng = engine.clone();
                        tokio::spawn(async move {
                            if let Err(err) = handle_connection(stream, eng).await {
                                warn!(error = %err, "IPC 连接处理结束");
                            }
                        });
                    }
                    Err(err) => {
                        error!(error = %err, "IPC accept 异常");
                        break;
                    }
                }
            }
            _ = shutdown_notify.notified() => {
                info!("收到 shutdown 信号，准备退出 kitbard");
                break;
            }
            _ = wait_for_os_signal() => {
                info!("收到系统终止信号，正在停止全部托管进程...");
                engine.shutdown().await;
                break;
            }
        }
    }

    #[cfg(unix)]
    {
        let sock = std::path::PathBuf::from(paths.ipc_endpoint());
        let _ = std::fs::remove_file(sock);
    }
    let _ = lock_file.unlock();
    info!("kitbard 已干净退出");
    Ok(())
}

async fn handle_connection(stream: BoxedIpcStream, engine: KitbarEngine) -> anyhow::Result<()> {
    let (read, mut write) = split_ipc(stream);
    let mut reader = BufReader::new(read);
    let mut line = String::new();

    while reader.read_line(&mut line).await? > 0 {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            line.clear();
            continue;
        }

        let req: RpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let err_resp = RpcResponse {
                    id: 0,
                    result: None,
                    error: Some(RpcError {
                        code: "BAD_REQUEST".into(),
                        message: format!("JSON-RPC 请求解析失败: {e}"),
                        hint: None,
                    }),
                };
                send_line(&mut write, &err_resp).await?;
                line.clear();
                continue;
            }
        };

        if req.method == "subscribe" {
            let ack = RpcResponse {
                id: req.id,
                result: Some(json!({ "subscribed": true })),
                error: None,
            };
            send_line(&mut write, &ack).await?;
            let mut rx = engine.subscribe();
            let shutdown = engine.shutdown_signal();

            // Immediately emit a fresh snapshot after subscribe ACK so UI is always aligned.
            let initial_event =
                kitbar_protocol::ipc::DaemonEvent::SnapshotUpdated(engine.snapshot().await);
            send_line(&mut write, &initial_event).await?;

            loop {
                tokio::select! {
                    ev = rx.recv() => {
                        match ev {
                            Ok(event) => {
                                if send_line(&mut write, &event).await.is_err() {
                                    break;
                                }
                            }
                            Err(RecvError::Lagged(_)) => {
                                let resync = kitbar_protocol::ipc::DaemonEvent::SnapshotUpdated(engine.snapshot().await);
                                if send_line(&mut write, &resync).await.is_err() {
                                    break;
                                }
                            }
                            Err(RecvError::Closed) => break,
                        }
                    }
                    _ = shutdown.notified() => break,
                }
            }
            break;
        }

        let resp = dispatch_rpc(req, &engine).await;
        send_line(&mut write, &resp).await?;
        line.clear();
    }

    Ok(())
}

async fn send_line<T: serde::Serialize, W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut W,
    msg: &T,
) -> anyhow::Result<()> {
    let mut text = serde_json::to_string(msg)?;
    text.push('\n');
    writer.write_all(text.as_bytes()).await?;
    writer.flush().await?;
    Ok(())
}

async fn dispatch_rpc(req: RpcRequest, engine: &KitbarEngine) -> RpcResponse {
    let id = req.id;
    let res: kitbar_core::Result<Value> = match req.method.as_str() {
        "hello" => Ok(serde_json::to_value(HelloResponse {
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            protocol_version: PROTOCOL_VERSION,
            kitbar_home: engine.paths().root.to_string_lossy().to_string(),
        })
        .unwrap_or(Value::Null)),
        "get_snapshot" => Ok(serde_json::to_value(engine.snapshot().await).unwrap_or(Value::Null)),
        "sync_catalog" => engine
            .sync_catalog()
            .await
            .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
        "start_system" => match parse_params::<SystemIdParam>(req.params) {
            Ok(p) => engine
                .start_system(&p.system_id)
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "stop_system" => match parse_params::<SystemIdParam>(req.params) {
            Ok(p) => engine
                .stop_system(&p.system_id)
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "restart_system" => match parse_params::<SystemIdParam>(req.params) {
            Ok(p) => engine
                .restart_system(&p.system_id)
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "upgrade_system" => match parse_params::<SystemIdParam>(req.params) {
            Ok(p) => engine
                .install_or_upgrade(&p.system_id)
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "rollback_system" => match parse_params::<RollbackParam>(req.params) {
            Ok(p) => engine
                .rollback(&p.system_id, p.version)
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "switch_branch" => match parse_params::<SwitchBranchParam>(req.params) {
            Ok(p) => engine
                .switch_branch(&p.system_id, p.branch, p.apply.unwrap_or(true))
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "switch_version" => match parse_params::<SwitchVersionParam>(req.params) {
            Ok(p) => engine
                .switch_version(&p.system_id, &p.version)
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "read_logs" => match parse_params::<ReadLogsParam>(req.params) {
            Ok(p) => engine
                .read_logs(&p.system_id, p.lines.unwrap_or(200))
                .await
                .map(|r| serde_json::to_value(r).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "run_doctor" => Ok(serde_json::to_value(engine.run_doctor().await).unwrap_or(Value::Null)),
        "fix_doctor" => match parse_params::<FixDoctorParam>(req.params) {
            Ok(p) => engine
                .fix_doctor(p.check_id)
                .await
                .map(|r| serde_json::to_value(r).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "update_settings" => match parse_params::<UpdateSettingsParams>(req.params) {
            Ok(p) => engine
                .update_settings(p)
                .await
                .map(|s| serde_json::to_value(s).unwrap_or(Value::Null)),
            Err(e) => Err(e),
        },
        "diagnostics" => Ok(json!({ "text": engine.diagnostics_text().await })),
        "shutdown_daemon" => {
            let eng = Arc::new(engine.clone());
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                eng.shutdown().await;
            });
            Ok(json!({ "ok": true }))
        }
        other => Err(KitbarError::Ipc(format!("未知 RPC 方法: {other}"))),
    };

    match res {
        Ok(result) => RpcResponse {
            id,
            result: Some(result),
            error: None,
        },
        Err(err) => RpcResponse {
            id,
            result: None,
            error: Some(err.to_rpc_error()),
        },
    }
}

fn parse_params<T: serde::de::DeserializeOwned>(params: Value) -> kitbar_core::Result<T> {
    let val = if params.is_null() { json!({}) } else { params };
    serde_json::from_value(val)
        .map_err(|e| KitbarError::Codec(format!("RPC 参数格式错误: {e}")))
}

#[cfg(unix)]
async fn wait_for_os_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut sigterm = signal(SignalKind::terminate()).expect("register SIGTERM");
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = sigterm.recv() => {}
    }
}

#[cfg(windows)]
async fn wait_for_os_signal() {
    let _ = tokio::signal::ctrl_c().await;
}
