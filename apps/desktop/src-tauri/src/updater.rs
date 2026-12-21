use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Url};
use tauri_plugin_updater::{Updater, UpdaterExt};
use tokio::sync::{Mutex, RwLock};
use tracing::{info, warn};

use crate::daemon_bridge::AppBridgeState;

pub const DEFAULT_UPDATER_ENDPOINT: &str =
    "https://github.com/IECOI/kitbar/releases/latest/download/latest.json";

const PROGRESS_EMIT_STEP_BYTES: u64 = 64 * 1024;
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(15);
const PERIODIC_CHECK_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AppUpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    Installing,
    Unconfigured,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppUpdateState {
    pub current_version: String,
    pub status: AppUpdateStatus,
    pub latest_version: Option<String>,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub message: Option<String>,
    pub checked_at: Option<String>,
}

impl AppUpdateState {
    pub fn initial(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            status: AppUpdateStatus::Idle,
            latest_version: None,
            release_notes: None,
            published_at: None,
            downloaded_bytes: 0,
            total_bytes: None,
            message: None,
            checked_at: None,
        }
    }
}

#[derive(Clone)]
pub struct AppUpdaterState {
    state: Arc<RwLock<AppUpdateState>>,
    op_lock: Arc<Mutex<()>>,
}

impl AppUpdaterState {
    pub fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(AppUpdateState::initial(env!("CARGO_PKG_VERSION")))),
            op_lock: Arc::new(Mutex::new(())),
        }
    }

    pub async fn get_state(&self) -> AppUpdateState {
        self.state.read().await.clone()
    }

    async fn update_and_emit<F>(&self, app: &AppHandle, mutate: F) -> AppUpdateState
    where
        F: FnOnce(&mut AppUpdateState),
    {
        let next = {
            let mut guard = self.state.write().await;
            mutate(&mut guard);
            guard.clone()
        };
        let _ = app.emit("kitbar://app-update", &next);
        next
    }
}

fn normalize_non_empty(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
}

fn now_rfc3339() -> String {
    Utc::now().to_rfc3339()
}

fn resolve_updater_pubkey(app: &AppHandle) -> Option<String> {
    if let Some(env_key) = normalize_non_empty(option_env!("KITBAR_UPDATER_PUBKEY")) {
        return Some(env_key);
    }

    let cfg_key = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("pubkey"))
        .and_then(|v| v.as_str());
    normalize_non_empty(cfg_key)
}

fn resolve_updater_endpoints(app: &AppHandle) -> Vec<String> {
    if let Ok(env_url) = std::env::var("KITBAR_UPDATER_ENDPOINT") {
        if let Some(trimmed) = normalize_non_empty(Some(&env_url)) {
            return vec![trimmed];
        }
    }

    if let Some(arr) = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|v| v.get("endpoints"))
        .and_then(|v| v.as_array())
    {
        let endpoints: Vec<String> = arr
            .iter()
            .filter_map(|v| normalize_non_empty(v.as_str()))
            .collect();
        if !endpoints.is_empty() {
            return endpoints;
        }
    }

    vec![DEFAULT_UPDATER_ENDPOINT.to_string()]
}

fn build_updater(app: &AppHandle) -> Result<Option<Updater>, String> {
    let Some(pubkey) = resolve_updater_pubkey(app) else {
        return Ok(None);
    };

    let raw_endpoints = resolve_updater_endpoints(app);
    let mut urls = Vec::with_capacity(raw_endpoints.len());
    for raw in raw_endpoints {
        let parsed = Url::parse(&raw)
            .map_err(|e| format!("无效的自动更新清单地址 {raw}: {e}"))?;
        urls.push(parsed);
    }

    let updater = app
        .updater_builder()
        .pubkey(pubkey)
        .endpoints(urls)
        .map_err(|e| format!("配置自动更新源失败: {e}"))?
        .build()
        .map_err(|e| format!("初始化自动更新器失败: {e}"))?;

    Ok(Some(updater))
}

pub async fn check_for_update(
    app: &AppHandle,
    updater_state: &AppUpdaterState,
    silent: bool,
) -> Result<AppUpdateState, String> {
    let _guard = updater_state.op_lock.lock().await;

    let current = updater_state.get_state().await;
    if matches!(
        current.status,
        AppUpdateStatus::Downloading | AppUpdateStatus::Installing
    ) {
        return Ok(current);
    }

    let updater = match build_updater(app) {
        Ok(Some(u)) => u,
        Ok(None) => {
            return Ok(updater_state
                .update_and_emit(app, |st| {
                    st.status = AppUpdateStatus::Unconfigured;
                    st.latest_version = None;
                    st.release_notes = None;
                    st.published_at = None;
                    st.downloaded_bytes = 0;
                    st.total_bytes = None;
                    st.checked_at = Some(now_rfc3339());
                    st.message = Some(
                        "当前构建未配置自动更新公钥，请通过正式发布包安装".to_string(),
                    );
                })
                .await);
        }
        Err(err) => {
            if silent {
                warn!(error = %err, "静默初始化自动更新器失败");
                return Ok(current);
            }
            let st = updater_state
                .update_and_emit(app, |st| {
                    st.status = AppUpdateStatus::Error;
                    st.checked_at = Some(now_rfc3339());
                    st.message = Some(err.clone());
                })
                .await;
            return Ok(st);
        }
    };

    updater_state
        .update_and_emit(app, |st| {
            st.status = AppUpdateStatus::Checking;
            st.downloaded_bytes = 0;
            st.total_bytes = None;
            st.message = Some("正在检查 Kitbar 客户端更新...".to_string());
        })
        .await;

    match updater.check().await {
        Ok(Some(update)) => {
            let version = update.version.clone();
            let notes = update.body.clone();
            let published = update.date.map(|d| d.to_string());
            info!(version = %version, "发现 Kitbar 客户端新版本");
            let next = updater_state
                .update_and_emit(app, |st| {
                    st.status = AppUpdateStatus::Available;
                    st.latest_version = Some(version.clone());
                    st.release_notes = notes;
                    st.published_at = published;
                    st.downloaded_bytes = 0;
                    st.total_bytes = None;
                    st.checked_at = Some(now_rfc3339());
                    st.message = Some(format!("发现 Kitbar v{version}，可立即更新"));
                })
                .await;
            Ok(next)
        }
        Ok(None) => {
            let next = updater_state
                .update_and_emit(app, |st| {
                    st.status = AppUpdateStatus::UpToDate;
                    st.latest_version = None;
                    st.release_notes = None;
                    st.published_at = None;
                    st.downloaded_bytes = 0;
                    st.total_bytes = None;
                    st.checked_at = Some(now_rfc3339());
                    st.message = Some("当前已是最新版本".to_string());
                })
                .await;
            Ok(next)
        }
        Err(err) => {
            if silent {
                warn!(error = %err, "后台静默检查 Kitbar 更新失败");
                let next = updater_state
                    .update_and_emit(app, |st| {
                        st.status = AppUpdateStatus::Idle;
                        st.checked_at = Some(now_rfc3339());
                        st.message = None;
                    })
                    .await;
                Ok(next)
            } else {
                let next = updater_state
                    .update_and_emit(app, |st| {
                        st.status = AppUpdateStatus::Error;
                        st.checked_at = Some(now_rfc3339());
                        st.message = Some(format!("检查更新失败: {err}"));
                    })
                    .await;
                Ok(next)
            }
        }
    }
}

pub async fn download_and_install_update(
    app: &AppHandle,
    bridge: &AppBridgeState,
    updater_state: &AppUpdaterState,
) -> Result<(), String> {
    let _guard = updater_state.op_lock.lock().await;

    let Some(updater) = build_updater(app)? else {
        updater_state
            .update_and_emit(app, |st| {
                st.status = AppUpdateStatus::Unconfigured;
                st.message = Some(
                    "当前构建未配置自动更新公钥，请通过正式发布包安装".to_string(),
                );
            })
            .await;
        return Err("当前构建未配置自动更新公钥".to_string());
    };

    let Some(update) = updater.check().await.map_err(|e| {
        format!("获取更新元数据失败: {e}")
    })? else {
        updater_state
            .update_and_emit(app, |st| {
                st.status = AppUpdateStatus::UpToDate;
                st.latest_version = None;
                st.release_notes = None;
                st.published_at = None;
                st.checked_at = Some(now_rfc3339());
                st.message = Some("当前已是最新版本".to_string());
            })
            .await;
        return Ok(());
    };

    let target_version = update.version.clone();
    updater_state
        .update_and_emit(app, |st| {
            st.status = AppUpdateStatus::Downloading;
            st.latest_version = Some(target_version.clone());
            st.downloaded_bytes = 0;
            st.total_bytes = None;
            st.message = Some(format!("正在下载 Kitbar v{target_version}..."));
        })
        .await;

    let mut downloaded: u64 = 0;
    let mut last_emitted: u64 = 0;
    let app_for_progress = app.clone();
    let state_for_progress = updater_state.state.clone();
    let version_for_progress = target_version.clone();

    let app_for_finish = app.clone();
    let state_for_finish = updater_state.state.clone();

    let bytes = match update
        .download(
            move |chunk_len, content_len| {
                downloaded = downloaded.saturating_add(chunk_len as u64);
                let should_emit = downloaded == chunk_len as u64
                    || downloaded.saturating_sub(last_emitted) >= PROGRESS_EMIT_STEP_BYTES
                    || content_len.map(|t| downloaded >= t).unwrap_or(false);
                if should_emit {
                    last_emitted = downloaded;
                    if let Ok(mut guard) = state_for_progress.try_write() {
                        guard.status = AppUpdateStatus::Downloading;
                        guard.downloaded_bytes = downloaded;
                        guard.total_bytes = content_len;
                        guard.message =
                            Some(format!("正在下载 Kitbar v{version_for_progress}..."));
                        let snap = guard.clone();
                        let _ = app_for_progress.emit("kitbar://app-update", &snap);
                    }
                }
            },
            move || {
                if let Ok(mut guard) = state_for_finish.try_write() {
                    guard.status = AppUpdateStatus::Installing;
                    guard.message = Some("校验签名并准备安装更新...".to_string());
                    let snap = guard.clone();
                    let _ = app_for_finish.emit("kitbar://app-update", &snap);
                }
            },
        )
        .await
    {
        Ok(b) => b,
        Err(err) => {
            let msg = format!("下载或校验更新失败: {err}");
            updater_state
                .update_and_emit(app, |st| {
                    st.status = AppUpdateStatus::Error;
                    st.message = Some(msg.clone());
                })
                .await;
            return Err(msg);
        }
    };

    updater_state
        .update_and_emit(app, |st| {
            st.status = AppUpdateStatus::Installing;
            st.message = Some("正在停止后台守护进程并安装更新...".to_string());
        })
        .await;

    // Ensure kitbard and managed child process trees release locks/ports before replacing binaries.
    crate::stop_daemon_before_exit(bridge, true).await;

    if let Err(err) = update.install(bytes) {
        let msg = format!("安装更新失败: {err}");
        updater_state
            .update_and_emit(app, |st| {
                st.status = AppUpdateStatus::Error;
                st.message = Some(msg.clone());
            })
            .await;
        return Err(msg);
    }

    app.restart();
}

pub fn spawn_startup_update_check(app: AppHandle, updater_state: AppUpdaterState) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(STARTUP_CHECK_DELAY).await;
        let _ = check_for_update(&app, &updater_state, true).await;

        let mut interval = tokio::time::interval(PERIODIC_CHECK_INTERVAL);
        // Consume the immediate first tick since we just ran the startup check.
        interval.tick().await;
        loop {
            interval.tick().await;
            let _ = check_for_update(&app, &updater_state, true).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initial_state_uses_idle_status_and_current_version() {
        let st = AppUpdateState::initial("0.2.0");
        assert_eq!(st.current_version, "0.2.0");
        assert_eq!(st.status, AppUpdateStatus::Idle);
        assert_eq!(st.downloaded_bytes, 0);
        assert!(st.latest_version.is_none());
        assert!(st.total_bytes.is_none());
    }

    #[test]
    fn update_state_serializes_with_camel_case_fields() {
        let mut st = AppUpdateState::initial("0.1.0");
        st.status = AppUpdateStatus::Available;
        st.latest_version = Some("0.2.0".to_string());
        st.downloaded_bytes = 128;
        st.total_bytes = Some(1024);

        let val = serde_json::to_value(&st).expect("serialize AppUpdateState");
        assert_eq!(val["currentVersion"], "0.1.0");
        assert_eq!(val["status"], "available");
        assert_eq!(val["latestVersion"], "0.2.0");
        assert_eq!(val["downloadedBytes"], 128);
        assert_eq!(val["totalBytes"], 1024);
    }

    #[test]
    fn normalize_non_empty_trims_and_rejects_blank_strings() {
        assert_eq!(normalize_non_empty(None), None);
        assert_eq!(normalize_non_empty(Some("")), None);
        assert_eq!(normalize_non_empty(Some("   \n\t ")), None);
        assert_eq!(
            normalize_non_empty(Some("  dW50cnVzdGVk \n")),
            Some("dW50cnVzdGVk".to_string())
        );
    }
}
