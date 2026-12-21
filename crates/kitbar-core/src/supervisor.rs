use std::collections::{BTreeMap, HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kitbar_protocol::ipc::{DaemonEvent, SystemRunState};
use kitbar_protocol::manifest::{HealthCheckSpec, RestartPolicy};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{broadcast, watch, Mutex, RwLock};
use tokio::task::JoinHandle;
use tracing::{info, warn};

use crate::error::{KitbarError, Result};
use crate::paths::KitbarPaths;

const MAX_MEMORY_LOG_LINES: usize = 500;
const MAX_LOG_FILE_BYTES: u64 = 5 * 1024 * 1024;
const MAX_ROTATED_LOGS: usize = 3;

#[derive(Debug, Clone)]
pub struct LaunchServiceConfig {
    pub system_id: String,
    pub work_dir: PathBuf,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub ports: Vec<u16>,
    pub graceful_shutdown_ms: u64,
    pub restart_policy: RestartPolicy,
    pub healthcheck: Option<HealthCheckSpec>,
}

#[derive(Debug, Clone, Default)]
pub struct RuntimeTelemetry {
    pub state: Option<SystemRunState>,
    pub pid: Option<u32>,
    pub started_at: Option<Instant>,
    pub health_detail: Option<String>,
    pub last_error: Option<String>,
}

struct SupervisedEntry {
    stop_tx: watch::Sender<bool>,
    handle: JoinHandle<()>,
    telemetry: Arc<RwLock<RuntimeTelemetry>>,
    logs: Arc<RwLock<VecDeque<String>>>,
}

#[derive(Clone)]
pub struct ProcessSupervisor {
    entries: Arc<Mutex<HashMap<String, SupervisedEntry>>>,
    events_tx: broadcast::Sender<DaemonEvent>,
    state_changed_tx: tokio::sync::mpsc::UnboundedSender<()>,
    paths: KitbarPaths,
}

impl ProcessSupervisor {
    pub fn new(
        paths: KitbarPaths,
        events_tx: broadcast::Sender<DaemonEvent>,
        state_changed_tx: tokio::sync::mpsc::UnboundedSender<()>,
    ) -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
            events_tx,
            state_changed_tx,
            paths,
        }
    }

    pub async fn start_service(&self, cfg: LaunchServiceConfig) -> Result<()> {
        self.stop_service(&cfg.system_id).await?;

        // Check declared ports before spawn so users receive clear port-conflict hints.
        for port in &cfg.ports {
            if is_tcp_port_bound(*port).await {
                let err = KitbarError::PortInUse {
                    system_id: cfg.system_id.clone(),
                    port: *port,
                };
                self.record_error_state(&cfg.system_id, err.to_string()).await;
                return Err(err);
            }
        }

        fs::create_dir_all(self.paths.logs_dir(&cfg.system_id))?;

        let (stop_tx, stop_rx) = watch::channel(false);
        let initial_state = if cfg.healthcheck.is_some() {
            SystemRunState::Starting
        } else {
            SystemRunState::Running
        };
        let telemetry = Arc::new(RwLock::new(RuntimeTelemetry {
            state: Some(initial_state),
            pid: None,
            started_at: None,
            health_detail: Some("正在启动...".to_string()),
            last_error: None,
        }));
        let logs = Arc::new(RwLock::new(VecDeque::with_capacity(MAX_MEMORY_LOG_LINES)));

        let log_file = self.paths.service_log_file(&cfg.system_id);
        let events_tx = self.events_tx.clone();
        let state_changed_tx = self.state_changed_tx.clone();
        let telemetry_clone = Arc::clone(&telemetry);
        let logs_clone = Arc::clone(&logs);

        let handle = tokio::spawn(run_supervisor_loop(
            cfg.clone(),
            log_file,
            stop_rx,
            telemetry_clone,
            logs_clone,
            events_tx,
            state_changed_tx,
        ));

        let mut guard = self.entries.lock().await;
        guard.insert(
            cfg.system_id,
            SupervisedEntry {
                stop_tx,
                handle,
                telemetry,
                logs,
            },
        );
        let _ = self.state_changed_tx.send(());
        Ok(())
    }

    pub async fn stop_service(&self, system_id: &str) -> Result<()> {
        let entry = {
            let mut guard = self.entries.lock().await;
            guard.remove(system_id)
        };
        if let Some(entry) = entry {
            let _ = entry.stop_tx.send(true);
            let _ = entry.handle.await;
            let _ = self.state_changed_tx.send(());
        }
        Ok(())
    }

    pub async fn stop_all(&self) {
        let entries: Vec<(String, SupervisedEntry)> = {
            let mut guard = self.entries.lock().await;
            guard.drain().collect()
        };
        for (_, entry) in &entries {
            let _ = entry.stop_tx.send(true);
        }
        for (id, entry) in entries {
            if let Err(err) = entry.handle.await {
                warn!(system_id = %id, error = %err, "停止守护进程任务时发生异常");
            }
        }
        let _ = self.state_changed_tx.send(());
    }

    pub async fn record_error_state(&self, system_id: &str, msg: String) {
        let telemetry = {
            let guard = self.entries.lock().await;
            guard.get(system_id).map(|e| Arc::clone(&e.telemetry))
        };
        if let Some(tel) = telemetry {
            let mut w = tel.write().await;
            w.state = Some(SystemRunState::Error);
            w.last_error = Some(msg);
            w.pid = None;
            w.started_at = None;
        }
        let _ = self.state_changed_tx.send(());
    }

    pub async fn telemetry_snapshot(&self) -> HashMap<String, RuntimeTelemetry> {
        let entries: Vec<(String, Arc<RwLock<RuntimeTelemetry>>)> = {
            let guard = self.entries.lock().await;
            guard
                .iter()
                .map(|(k, v)| (k.clone(), Arc::clone(&v.telemetry)))
                .collect()
        };
        let mut out = HashMap::with_capacity(entries.len());
        for (id, tel) in entries {
            out.insert(id, tel.read().await.clone());
        }
        out
    }

    pub async fn is_running(&self, system_id: &str) -> bool {
        let tel = {
            let guard = self.entries.lock().await;
            guard.get(system_id).map(|e| Arc::clone(&e.telemetry))
        };
        let Some(tel) = tel else {
            return false;
        };
        let running = matches!(
            tel.read().await.state,
            Some(SystemRunState::Running | SystemRunState::Starting | SystemRunState::Degraded)
        );
        running
    }

    pub async fn read_recent_logs(&self, system_id: &str, max_lines: usize) -> Vec<String> {
        let log_file = self.paths.service_log_file(system_id);
        if log_file.exists() {
            if let Ok(content) = fs::read_to_string(&log_file) {
                let all: Vec<String> = content.lines().map(|l| l.to_string()).collect();
                let start = all.len().saturating_sub(max_lines);
                return all[start..].to_vec();
            }
        }
        let logs = {
            let guard = self.entries.lock().await;
            guard.get(system_id).map(|e| Arc::clone(&e.logs))
        };
        if let Some(logs) = logs {
            let r = logs.read().await;
            let start = r.len().saturating_sub(max_lines);
            return r.iter().skip(start).cloned().collect();
        }
        Vec::new()
    }
}

async fn run_supervisor_loop(
    cfg: LaunchServiceConfig,
    log_file: PathBuf,
    mut stop_rx: watch::Receiver<bool>,
    telemetry: Arc<RwLock<RuntimeTelemetry>>,
    logs: Arc<RwLock<VecDeque<String>>>,
    events_tx: broadcast::Sender<DaemonEvent>,
    state_changed_tx: tokio::sync::mpsc::UnboundedSender<()>,
) {
    let mut attempt: u32 = 0;

    loop {
        if *stop_rx.borrow() {
            break;
        }

        match spawn_managed_process(&cfg) {
            Ok((mut child, job_guard)) => {
                let pid = child.id();
                let spawned_at = Instant::now();

                {
                    let mut w = telemetry.write().await;
                    w.pid = pid;
                    w.started_at = Some(Instant::now());
                    w.last_error = None;
                    if cfg.healthcheck.is_some() {
                        w.state = Some(SystemRunState::Starting);
                        w.health_detail = Some("等待健康检查通过...".to_string());
                    } else {
                        w.state = Some(SystemRunState::Running);
                        w.health_detail = Some("进程运行中".to_string());
                    }
                }
                let _ = state_changed_tx.send(());

                let file_writer = Arc::new(std::sync::Mutex::new(RotatingLogWriter::new(
                    log_file.clone(),
                )));
                if let Some(stdout) = child.stdout.take() {
                    tokio::spawn(pump_stream_logs(
                        cfg.system_id.clone(),
                        stdout,
                        false,
                        Arc::clone(&file_writer),
                        Arc::clone(&logs),
                        events_tx.clone(),
                    ));
                }
                if let Some(stderr) = child.stderr.take() {
                    tokio::spawn(pump_stream_logs(
                        cfg.system_id.clone(),
                        stderr,
                        true,
                        Arc::clone(&file_writer),
                        Arc::clone(&logs),
                        events_tx.clone(),
                    ));
                }

                let hc_handle = cfg.healthcheck.clone().map(|spec| {
                    tokio::spawn(run_healthcheck_loop(
                        spec,
                        Arc::clone(&telemetry),
                        state_changed_tx.clone(),
                    ))
                });

                let stop_requested: bool;
                let exit_status;

                tokio::select! {
                    status = child.wait() => {
                        stop_requested = *stop_rx.borrow();
                        exit_status = Some(status);
                    }
                    _ = stop_rx.changed() => {
                        stop_requested = true;
                        exit_status = None;
                        terminate_process_tree(&mut child, job_guard, cfg.graceful_shutdown_ms).await;
                    }
                }

                if let Some(hc) = hc_handle {
                    hc.abort();
                }

                if stop_requested {
                    let mut w = telemetry.write().await;
                    w.state = Some(SystemRunState::Stopped);
                    w.pid = None;
                    w.started_at = None;
                    w.health_detail = Some("已停止".to_string());
                    let _ = state_changed_tx.send(());
                    break;
                }

                let exit_desc = match exit_status {
                    Some(Ok(st)) => format!("进程意外退出（退出码: {st}）"),
                    Some(Err(e)) => format!("等待进程状态失败: {e}"),
                    None => "进程退出".to_string(),
                };
                if spawned_at.elapsed() >= Duration::from_secs(10) {
                    attempt = 0;
                }
                warn!(system_id = %cfg.system_id, "{exit_desc}");

                if cfg.restart_policy.enabled && attempt < cfg.restart_policy.max_retries {
                    attempt += 1;
                    let backoff_ms = (cfg.restart_policy.initial_backoff_ms)
                        .saturating_mul(1u64 << (attempt.saturating_sub(1).min(8)))
                        .min(cfg.restart_policy.max_backoff_ms);
                    {
                        let mut w = telemetry.write().await;
                        w.state = Some(SystemRunState::Starting);
                        w.pid = None;
                        w.started_at = None;
                        w.last_error = Some(format!(
                            "{exit_desc}，将在 {backoff_ms}ms 后第 {attempt} 次重试"
                        ));
                    }
                    let _ = state_changed_tx.send(());

                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                        _ = stop_rx.changed() => {
                            if *stop_rx.borrow() {
                                let mut w = telemetry.write().await;
                                w.state = Some(SystemRunState::Stopped);
                                w.pid = None;
                                w.started_at = None;
                                let _ = state_changed_tx.send(());
                                break;
                            }
                        }
                    }
                    continue;
                }

                let mut w = telemetry.write().await;
                w.state = Some(SystemRunState::Error);
                w.pid = None;
                w.started_at = None;
                w.last_error = Some(exit_desc);
                let _ = state_changed_tx.send(());
                break;
            }
            Err(err) => {
                let detail = match &err {
                    KitbarError::Process(msg) => msg.clone(),
                    other => other.to_string(),
                };
                warn!(
                    system_id = %cfg.system_id,
                    command = %cfg.command,
                    error = %detail,
                    "拉起托管服务进程失败"
                );
                let log_line = format!("[KITBAR] 启动失败: {detail}");
                RotatingLogWriter::new(log_file.clone()).write_line(&log_line);
                {
                    let mut buf = logs.write().await;
                    if buf.len() >= MAX_MEMORY_LOG_LINES {
                        buf.pop_front();
                    }
                    buf.push_back(log_line.clone());
                }
                let _ = events_tx.send(DaemonEvent::LogLine {
                    system_id: cfg.system_id.clone(),
                    line: log_line,
                });

                let mut w = telemetry.write().await;
                w.state = Some(SystemRunState::Error);
                w.pid = None;
                w.started_at = None;
                w.last_error = Some(detail);
                let _ = state_changed_tx.send(());
                break;
            }
        }
    }
}

async fn run_healthcheck_loop(
    spec: HealthCheckSpec,
    telemetry: Arc<RwLock<RuntimeTelemetry>>,
    state_changed_tx: tokio::sync::mpsc::UnboundedSender<()>,
) {
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .build()
        .ok();

    let (interval_ms, timeout_ms, failure_threshold) = match &spec {
        HealthCheckSpec::Http {
            interval_ms,
            timeout_ms,
            failure_threshold,
            ..
        } => (*interval_ms, *timeout_ms, *failure_threshold),
        HealthCheckSpec::Tcp {
            interval_ms,
            timeout_ms,
            failure_threshold,
            ..
        } => (*interval_ms, *timeout_ms, *failure_threshold),
    };

    tokio::time::sleep(Duration::from_millis(180)).await;
    let mut consecutive_failures: u32 = 0;

    loop {
        let check_res = match &spec {
            HealthCheckSpec::Http { url, .. } => {
                if let Some(client) = &http {
                    match client
                        .get(url)
                        .timeout(Duration::from_millis(timeout_ms))
                        .send()
                        .await
                    {
                        Ok(resp) if resp.status().is_success() => {
                            Ok(format!("健康 ({})", resp.status().as_u16()))
                        }
                        Ok(resp) => Err(format!("HTTP 状态异常: {}", resp.status())),
                        Err(e) => Err(format!("健康探针未就绪: {e}")),
                    }
                } else {
                    Err("HTTP 客户端初始化失败".to_string())
                }
            }
            HealthCheckSpec::Tcp { host, port, .. } => {
                match tokio::time::timeout(
                    Duration::from_millis(timeout_ms),
                    tokio::net::TcpStream::connect((host.as_str(), *port)),
                )
                .await
                {
                    Ok(Ok(_)) => Ok(format!("TCP :{port} 连通")),
                    Ok(Err(e)) => Err(format!("TCP :{port} 未就绪: {e}")),
                    Err(_) => Err(format!("TCP :{port} 探测超时")),
                }
            }
        };

        let mut changed = false;
        {
            let mut w = telemetry.write().await;
            match check_res {
                Ok(detail) => {
                    consecutive_failures = 0;
                    if w.state != Some(SystemRunState::Running)
                        || w.health_detail.as_deref() != Some(&detail)
                    {
                        w.state = Some(SystemRunState::Running);
                        w.health_detail = Some(detail);
                        changed = true;
                    }
                }
                Err(err_msg) => {
                    consecutive_failures += 1;
                    if consecutive_failures >= failure_threshold.max(1)
                        && w.state == Some(SystemRunState::Running)
                    {
                        w.state = Some(SystemRunState::Degraded);
                        w.health_detail = Some(err_msg);
                        changed = true;
                    } else if w.state == Some(SystemRunState::Starting) {
                        w.health_detail = Some(err_msg);
                    }
                }
            }
        }
        if changed {
            let _ = state_changed_tx.send(());
        }

        tokio::time::sleep(Duration::from_millis(interval_ms.max(500))).await;
    }
}

async fn pump_stream_logs<R: tokio::io::AsyncRead + Unpin>(
    system_id: String,
    reader: R,
    is_stderr: bool,
    writer: Arc<std::sync::Mutex<RotatingLogWriter>>,
    mem_logs: Arc<RwLock<VecDeque<String>>>,
    events_tx: broadcast::Sender<DaemonEvent>,
) {
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        let formatted = if is_stderr && !line.starts_with('[') {
            format!("[STDERR] {line}")
        } else {
            line
        };
        if let Ok(mut w) = writer.lock() {
            w.write_line(&formatted);
        }
        {
            let mut buf = mem_logs.write().await;
            if buf.len() >= MAX_MEMORY_LOG_LINES {
                buf.pop_front();
            }
            buf.push_back(formatted.clone());
        }
        let _ = events_tx.send(DaemonEvent::LogLine {
            system_id: system_id.clone(),
            line: formatted,
        });
    }
}

struct RotatingLogWriter {
    path: PathBuf,
}

impl RotatingLogWriter {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn write_line(&mut self, line: &str) {
        if let Ok(meta) = fs::metadata(&self.path) {
            if meta.len() >= MAX_LOG_FILE_BYTES {
                self.rotate();
            }
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&self.path) {
            let _ = writeln!(file, "{line}");
        }
    }

    fn rotate(&self) {
        for idx in (1..MAX_ROTATED_LOGS).rev() {
            let src = rotated_path(&self.path, idx);
            let dst = rotated_path(&self.path, idx + 1);
            if src.exists() {
                let _ = fs::rename(&src, &dst);
            }
        }
        if self.path.exists() {
            let _ = fs::rename(&self.path, rotated_path(&self.path, 1));
        }
    }
}

fn rotated_path(base: &Path, idx: usize) -> PathBuf {
    let name = base
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("service.log");
    base.with_file_name(format!("{name}.{idx}"))
}

pub async fn run_bootstrap_hook(
    work_dir: &Path,
    command: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
    log_path: &Path,
) -> Result<()> {
    let resolved_cmd = resolve_command_path(work_dir, command, env);
    let mut cmd = Command::new(&resolved_cmd);
    cmd.current_dir(work_dir)
        .args(args)
        .envs(env)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = match tokio::time::timeout(Duration::from_secs(30), cmd.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(e)) => {
            let detail = e.to_string();
            append_bootstrap_log(
                log_path,
                &format!("=== bootstrap `{command}` failed: {detail} ==="),
            );
            return Err(KitbarError::BootstrapFailed {
                hook: command.to_string(),
                detail,
            });
        }
        Err(_) => {
            let detail = "执行超时（>30s）".to_string();
            append_bootstrap_log(
                log_path,
                &format!("=== bootstrap `{command}` failed: {detail} ==="),
            );
            return Err(KitbarError::BootstrapFailed {
                hook: command.to_string(),
                detail,
            });
        }
    };

    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(
            file,
            "=== bootstrap `{command}` exit={:?} ===",
            output.status.code()
        );
        let _ = file.write_all(&output.stdout);
        let _ = file.write_all(&output.stderr);
    }

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(KitbarError::BootstrapFailed {
            hook: command.to_string(),
            detail: format!("退出码 {:?}: {}", output.status.code(), stderr.trim()),
        });
    }
    Ok(())
}

pub async fn is_tcp_port_bound(port: u16) -> bool {
    tokio::time::timeout(
        Duration::from_millis(200),
        tokio::net::TcpStream::connect(("127.0.0.1", port)),
    )
    .await
    .map(|r| r.is_ok())
    .unwrap_or(false)
}

fn append_bootstrap_log(log_path: &Path, line: &str) {
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(log_path) {
        let _ = writeln!(file, "{line}");
    }
}

fn resolve_command_path(
    work_dir: &Path,
    command: &str,
    env: &BTreeMap<String, String>,
) -> PathBuf {
    let p = Path::new(command);
    if p.is_absolute() {
        p.to_path_buf()
    } else if command.contains('/') || command.contains('\\') {
        work_dir.join(p)
    } else {
        // Resolve plain command name (e.g. "node", "python3") against child `env["PATH"]`.
        crate::env::resolve_executable_in_env(command, env)
            .unwrap_or_else(|| p.to_path_buf())
    }
}

#[cfg(unix)]
struct ProcessTreeGuard;

#[cfg(unix)]
fn spawn_managed_process(cfg: &LaunchServiceConfig) -> Result<(Child, ProcessTreeGuard)> {
    let mut cmd = Command::new(resolve_command_path(&cfg.work_dir, &cfg.command, &cfg.env));
    cmd.current_dir(&cfg.work_dir)
        .args(&cfg.args)
        .envs(&cfg.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Place managed daemon into its own process group (pgid == child_pid) so killpg tears down the full tree.
    cmd.process_group(0);

    let child = cmd
        .spawn()
        .map_err(|e| KitbarError::Process(format!("无法执行命令 `{}`: {e}", cfg.command)))?;
    info!(system_id = %cfg.system_id, pid = ?child.id(), "已拉起托管进程组");
    Ok((child, ProcessTreeGuard))
}

#[cfg(unix)]
async fn terminate_process_tree(
    child: &mut Child,
    _guard: ProcessTreeGuard,
    graceful_shutdown_ms: u64,
) {
    let Some(pid) = child.id() else {
        return;
    };
    let pgid = -(pid as libc::pid_t);
    // SAFETY: `pgid` is the negated PID of the spawned process group leader (`process_group(0)`).
    unsafe {
        libc::kill(pgid, libc::SIGTERM);
    }

    let deadline = Instant::now() + Duration::from_millis(graceful_shutdown_ms.max(200));
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
            _ => break,
        }
    }

    // SAFETY: Force-terminate remaining processes in the same isolated process group after graceful timeout.
    unsafe {
        libc::kill(pgid, libc::SIGKILL);
    }
    let _ = child.wait().await;
}

#[cfg(windows)]
struct ProcessTreeGuard {
    job_handle: windows_sys::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
// SAFETY: Win32 Job Object HANDLE is thread-safe for assignment and CloseHandle on drop.
unsafe impl Send for ProcessTreeGuard {}
#[cfg(windows)]
// SAFETY: Win32 Job Object HANDLE is opaque kernel handle safe across threads.
unsafe impl Sync for ProcessTreeGuard {}

#[cfg(windows)]
impl Drop for ProcessTreeGuard {
    fn drop(&mut self) {
        if !self.job_handle.is_null() {
            // SAFETY: `job_handle` was returned by CreateJobObjectW and is closed exactly once on Drop.
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.job_handle);
            }
        }
    }
}

#[cfg(windows)]
fn spawn_managed_process(cfg: &LaunchServiceConfig) -> Result<(Child, ProcessTreeGuard)> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    // SAFETY: Passing null security attributes and unnamed job object per Win32 CreateJobObjectW spec.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(KitbarError::Process("创建 Win32 Job Object 失败".into()));
    }

    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `info` is properly zeroed and sized as JOBOBJECT_EXTENDED_LIMIT_INFORMATION.
    let ok = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if ok == 0 {
        // SAFETY: Clean up created job handle before returning error.
        unsafe { CloseHandle(job) };
        return Err(KitbarError::Process(
            "配置 JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE 失败".into(),
        ));
    }

    let mut cmd = Command::new(resolve_command_path(&cfg.work_dir, &cfg.command, &cfg.env));
    cmd.current_dir(&cfg.work_dir)
        .args(&cfg.args)
        .envs(&cfg.env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);

    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            // SAFETY: Close job handle on spawn failure.
            unsafe { CloseHandle(job) };
            return Err(KitbarError::Process(format!(
                "无法执行命令 `{}`: {e}",
                cfg.command
            )));
        }
    };

    if let Some(raw_handle) = child.raw_handle() {
        // SAFETY: `job` is valid and `raw_handle` is the live Win32 process handle of `child`.
        let assigned = unsafe { AssignProcessToJobObject(job, raw_handle as _) };
        if assigned == 0 {
            warn!(system_id = %cfg.system_id, "AssignProcessToJobObject 返回 0");
        }
    }

    info!(system_id = %cfg.system_id, pid = ?child.id(), "已拉起 Win32 Job Object 托管进程");
    Ok((child, ProcessTreeGuard { job_handle: job }))
}

#[cfg(windows)]
async fn terminate_process_tree(
    child: &mut Child,
    guard: ProcessTreeGuard,
    _graceful_shutdown_ms: u64,
) {
    // Dropping `guard` closes the Job handle, immediately terminating the whole process tree via KILL_ON_JOB_CLOSE.
    drop(guard);
    let _ = child.wait().await;
}
