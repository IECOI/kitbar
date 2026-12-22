mod bug_report;
mod daemon_bridge;
mod tray;
mod updater;

use std::time::Duration;

use bug_report::{BugReportBundle, BugReportContext, BugReportRequest};
use daemon_bridge::{ensure_daemon_running, spawn_event_listener, AppBridgeState};
use kitbar_core::KitbarPaths;
use kitbar_protocol::ipc::{
    DaemonSnapshot, DoctorReport, ReadLogsResponse, UpdateSettingsParams,
};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager, State, WindowEvent};
use tauri_plugin_opener::OpenerExt;
use tracing_subscriber::EnvFilter;
use updater::{AppUpdateState, AppUpdaterState};

#[tauri::command]
async fn get_snapshot(state: State<'_, AppBridgeState>) -> Result<DaemonSnapshot, String> {
    if let Err(err) = ensure_daemon_running(&state.paths).await {
        return Err(err.to_string());
    }
    let snap: DaemonSnapshot = state
        .client
        .call("get_snapshot", Value::Null)
        .await
        .map_err(|e| e.to_string())?;
    *state.last_snapshot.write().await = Some(snap.clone());
    Ok(snap)
}

#[tauri::command]
async fn sync_catalog(state: State<'_, AppBridgeState>) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call("sync_catalog", Value::Null)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_system(
    state: State<'_, AppBridgeState>,
    system_id: String,
) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call("start_system", json!({ "systemId": system_id }))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn stop_system(
    state: State<'_, AppBridgeState>,
    system_id: String,
) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call("stop_system", json!({ "systemId": system_id }))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn restart_system(
    state: State<'_, AppBridgeState>,
    system_id: String,
) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call("restart_system", json!({ "systemId": system_id }))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn upgrade_system(
    state: State<'_, AppBridgeState>,
    system_id: String,
) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call("upgrade_system", json!({ "systemId": system_id }))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn rollback_system(
    state: State<'_, AppBridgeState>,
    system_id: String,
    version: Option<String>,
) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call(
            "rollback_system",
            json!({ "systemId": system_id, "version": version }),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn switch_branch(
    state: State<'_, AppBridgeState>,
    system_id: String,
    branch: Option<String>,
    apply: Option<bool>,
) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call(
            "switch_branch",
            json!({
                "systemId": system_id,
                "branch": branch,
                "apply": apply.unwrap_or(true),
            }),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn switch_version(
    state: State<'_, AppBridgeState>,
    system_id: String,
    version: String,
) -> Result<DaemonSnapshot, String> {
    state
        .client
        .call(
            "switch_version",
            json!({ "systemId": system_id, "version": version }),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn read_logs(
    state: State<'_, AppBridgeState>,
    system_id: String,
    lines: Option<usize>,
) -> Result<ReadLogsResponse, String> {
    state
        .client
        .call(
            "read_logs",
            json!({ "systemId": system_id, "lines": lines.unwrap_or(200) }),
        )
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn run_doctor(state: State<'_, AppBridgeState>) -> Result<DoctorReport, String> {
    state
        .client
        .call("run_doctor", Value::Null)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn fix_doctor(
    state: State<'_, AppBridgeState>,
    check_id: Option<String>,
) -> Result<DoctorReport, String> {
    state
        .client
        .call("fix_doctor", json!({ "checkId": check_id }))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn update_settings(
    state: State<'_, AppBridgeState>,
    params: UpdateSettingsParams,
) -> Result<DaemonSnapshot, String> {
    let val = serde_json::to_value(params).map_err(|e| e.to_string())?;
    state
        .client
        .call("update_settings", val)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_diagnostics(state: State<'_, AppBridgeState>) -> Result<String, String> {
    let val: Value = state
        .client
        .call("diagnostics", Value::Null)
        .await
        .map_err(|e| e.to_string())?;
    Ok(val
        .get("text")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string())
}

#[tauri::command]
async fn get_bug_report_context(
    state: State<'_, AppBridgeState>,
) -> Result<BugReportContext, String> {
    Ok(bug_report::get_context(&state).await)
}

#[tauri::command]
async fn prepare_bug_report(
    state: State<'_, AppBridgeState>,
    request: BugReportRequest,
) -> Result<BugReportBundle, String> {
    Ok(bug_report::prepare_report(&state, &request).await)
}

#[tauri::command]
async fn open_bug_report(
    app: AppHandle,
    state: State<'_, AppBridgeState>,
    request: BugReportRequest,
) -> Result<BugReportBundle, String> {
    let bundle = bug_report::prepare_report(&state, &request).await;
    app.opener()
        .open_url(&bundle.issue_url, None::<&str>)
        .map_err(|e| e.to_string())?;
    Ok(bundle)
}

#[tauri::command]
fn set_pinned(state: State<'_, AppBridgeState>, pinned: bool) {
    state.set_pinned(pinned);
}

#[tauri::command]
fn hide_popover(window: tauri::WebviewWindow) {
    let _ = window.hide();
}

#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_logs_dir(app: AppHandle, state: State<'_, AppBridgeState>, system_id: Option<String>) -> Result<(), String> {
    let dir = match system_id {
        Some(id) => state.paths.logs_dir(&id),
        None => state.paths.daemon_logs_dir(),
    };
    let _ = std::fs::create_dir_all(&dir);
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_home_dir(app: AppHandle, state: State<'_, AppBridgeState>) -> Result<(), String> {
    let _ = state.paths.ensure_base_dirs();
    app.opener()
        .open_path(state.paths.root.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_app_update_state(
    updater_state: State<'_, AppUpdaterState>,
) -> Result<AppUpdateState, String> {
    Ok(updater_state.get_state().await)
}

#[tauri::command]
async fn check_app_update(
    app: AppHandle,
    updater_state: State<'_, AppUpdaterState>,
) -> Result<AppUpdateState, String> {
    updater::check_for_update(&app, &updater_state, false).await
}

#[tauri::command]
async fn install_app_update(
    app: AppHandle,
    state: State<'_, AppBridgeState>,
    updater_state: State<'_, AppUpdaterState>,
) -> Result<(), String> {
    updater::download_and_install_update(&app, &state, &updater_state).await
}

#[tauri::command]
async fn quit_app(app: AppHandle, state: State<'_, AppBridgeState>) -> Result<(), String> {
    graceful_quit(&app, &state, false).await;
    Ok(())
}

pub async fn stop_daemon_before_exit(state: &AppBridgeState, force_stop_daemon: bool) {
    let keep_daemon = if force_stop_daemon {
        false
    } else {
        state
            .last_snapshot
            .read()
            .await
            .as_ref()
            .map(|s| s.keep_daemon_on_quit)
            .unwrap_or(false)
    };

    if !keep_daemon {
        let _ = tokio::time::timeout(
            Duration::from_secs(4),
            state.client.call_raw("shutdown_daemon", Value::Null),
        )
        .await;
        for _ in 0..15 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if state.client.hello().await.is_err() {
                break;
            }
        }
    }
}

pub async fn graceful_quit(app: &AppHandle, state: &AppBridgeState, force_stop_daemon: bool) {
    stop_daemon_before_exit(state, force_stop_daemon).await;
    app.exit(0);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,kitbar_desktop_lib=info".into()),
        )
        .try_init();

    let paths = KitbarPaths::resolve().expect("无法解析 KITBAR_HOME 目录");
    let _ = paths.ensure_base_dirs();
    let bridge_state = AppBridgeState::new(paths);
    let updater_state = AppUpdaterState::new();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(bridge_state.clone())
        .manage(updater_state.clone())
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            tray::setup_tray(&handle, bridge_state.clone(), updater_state.clone())?;
            spawn_event_listener(handle.clone(), bridge_state.clone());
            updater::spawn_startup_update_check(handle.clone(), updater_state.clone());

            if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_theme(Some(tauri::Theme::Light));

                #[cfg(target_os = "macos")]
                {
                    use objc2_app_kit::{NSWindow, NSWindowCollectionBehavior};
                    use tauri::window::{Effect, EffectState, EffectsBuilder};
                    let _ = window.set_visible_on_all_workspaces(true);
                    if let Ok(ptr) = window.ns_window() {
                        if !ptr.is_null() {
                            // SAFETY: `window.ns_window()` returns a valid AppKit NSWindow pointer owned by Tauri on the main thread during setup.
                            let ns_win = unsafe { &*(ptr as *const NSWindow) };
                            ns_win.setCollectionBehavior(
                                NSWindowCollectionBehavior::CanJoinAllSpaces
                                    | NSWindowCollectionBehavior::FullScreenAuxiliary,
                            );
                        }
                    }
                    let _ = window.set_shadow(true);
                    let _ = window.set_effects(
                        EffectsBuilder::new()
                            .effect(Effect::Popover)
                            .state(EffectState::Active)
                            .radius(14.0)
                            .build(),
                    );
                }

                let win_for_events = window.clone();
                let st_for_events = bridge_state.clone();
                window.on_window_event(move |event| match event {
                    WindowEvent::CloseRequested { api, .. } => {
                        api.prevent_close();
                        let _ = win_for_events.hide();
                    }
                    WindowEvent::Focused(false) if !st_for_events.is_pinned() => {
                        st_for_events.mark_blurred();
                        let _ = win_for_events.hide();
                    }
                    _ => {}
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            sync_catalog,
            start_system,
            stop_system,
            restart_system,
            upgrade_system,
            rollback_system,
            switch_branch,
            switch_version,
            read_logs,
            run_doctor,
            fix_doctor,
            update_settings,
            get_diagnostics,
            get_bug_report_context,
            prepare_bug_report,
            open_bug_report,
            set_pinned,
            hide_popover,
            open_external_url,
            open_logs_dir,
            open_home_dir,
            get_app_update_state,
            check_app_update,
            install_app_update,
            quit_app,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Kitbar 失败");
}
