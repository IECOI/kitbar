use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::Utc;
use kitbar_protocol::ipc::{
    BootstrapProgress, BranchSummaryView, DaemonEvent, DaemonSnapshot, DoctorReport, OverallHealth,
    ReadLogsResponse, ReleaseEntryView, SystemRunState, SystemStatusView, UpdateSettingsParams,
};
use kitbar_protocol::manifest::{
    is_below_min_version, is_update_available, parse_semver, CatalogSystemEntry, ReleaseNotes,
    SystemKind, SystemManifest, TeamCatalog,
};
use kitbar_protocol::PROTOCOL_VERSION;
use tokio::sync::{broadcast, Mutex, Notify, RwLock};
use tracing::{info, warn};

use crate::config::{InstalledSystemRecord, KitbarConfig, KitbarState};
use crate::doctor::{apply_path_shim_fix, run_doctor};
use crate::error::{KitbarError, Result};
use crate::paths::KitbarPaths;
use crate::registry::{select_artifact, RegistryClient};
use crate::slots::{
    gc_old_releases, install_release, list_installed_versions, resolve_current_dir,
    resolve_rel_path, switch_current, sync_cli_shims,
};
use crate::supervisor::{
    run_bootstrap_hook, LaunchServiceConfig, ProcessSupervisor, RuntimeTelemetry,
};

#[derive(Clone)]
pub struct KitbarEngine {
    inner: Arc<EngineInner>,
}

struct EngineInner {
    paths: KitbarPaths,
    registry: RegistryClient,
    supervisor: ProcessSupervisor,
    config: RwLock<KitbarConfig>,
    state: RwLock<KitbarState>,
    catalog: RwLock<Option<TeamCatalog>>,
    manifests: RwLock<HashMap<String, SystemManifest>>,
    offline_mode: RwLock<bool>,
    sync_error: RwLock<Option<String>>,
    bootstrap: RwLock<BootstrapProgress>,
    busy_systems: RwLock<HashMap<String, SystemRunState>>,
    system_errors: RwLock<HashMap<String, String>>,
    op_locks: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
    events_tx: broadcast::Sender<DaemonEvent>,
    state_changed_tx: tokio::sync::mpsc::UnboundedSender<()>,
    shutdown_notify: Arc<Notify>,
}

impl KitbarEngine {
    pub fn new(paths: KitbarPaths, registry_override: Option<String>) -> Result<Self> {
        paths.ensure_base_dirs()?;
        let mut config = KitbarConfig::load_or_create(&paths)?;
        if let Some(url) = registry_override {
            if !url.trim().is_empty() && config.registry_url != url {
                config.registry_url = url;
                config.save(&paths)?;
            }
        }
        let state = KitbarState::load_or_default(&paths)?;
        let registry = RegistryClient::new()?;
        let (events_tx, _) = broadcast::channel(256);
        let (state_changed_tx, mut state_changed_rx) = tokio::sync::mpsc::unbounded_channel();
        let supervisor = ProcessSupervisor::new(
            paths.clone(),
            events_tx.clone(),
            state_changed_tx.clone(),
        );

        let inner = Arc::new(EngineInner {
            paths,
            registry,
            supervisor,
            config: RwLock::new(config),
            state: RwLock::new(state),
            catalog: RwLock::new(None),
            manifests: RwLock::new(HashMap::new()),
            offline_mode: RwLock::new(false),
            sync_error: RwLock::new(None),
            bootstrap: RwLock::new(BootstrapProgress {
                active: false,
                stage: "idle".into(),
                completed: 0,
                total: 0,
                message: "就绪".into(),
            }),
            busy_systems: RwLock::new(HashMap::new()),
            system_errors: RwLock::new(HashMap::new()),
            op_locks: std::sync::Mutex::new(HashMap::new()),
            events_tx,
            state_changed_tx,
            shutdown_notify: Arc::new(Notify::new()),
        });

        let engine = Self {
            inner: Arc::clone(&inner),
        };

        // Coalesce frequent supervisor/state updates into clean SnapshotUpdated broadcasts.
        let engine_bg = engine.clone();
        tokio::spawn(async move {
            while state_changed_rx.recv().await.is_some() {
                while state_changed_rx.try_recv().is_ok() {}
                let snap = engine_bg.snapshot().await;
                let _ = engine_bg
                    .inner
                    .events_tx
                    .send(DaemonEvent::SnapshotUpdated(snap));
            }
        });

        Ok(engine)
    }

    pub fn paths(&self) -> &KitbarPaths {
        &self.inner.paths
    }

    pub fn subscribe(&self) -> broadcast::Receiver<DaemonEvent> {
        self.inner.events_tx.subscribe()
    }

    pub fn shutdown_signal(&self) -> Arc<Notify> {
        Arc::clone(&self.inner.shutdown_notify)
    }

    fn system_op_lock(&self, id: &str) -> Arc<Mutex<()>> {
        let mut guard = self.inner.op_locks.lock().expect("op_locks poisoned");
        Arc::clone(
            guard
                .entry(id.to_string())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    }

    fn notify_snapshot(&self) {
        let _ = self.inner.state_changed_tx.send(());
    }

    async fn set_bootstrap(&self, active: bool, stage: &str, completed: u32, total: u32, message: &str) {
        let progress = BootstrapProgress {
            active,
            stage: stage.to_string(),
            completed,
            total,
            message: message.to_string(),
        };
        *self.inner.bootstrap.write().await = progress.clone();
        let _ = self
            .inner
            .events_tx
            .send(DaemonEvent::BootstrapProgress(progress));
        self.notify_snapshot();
    }

    /// Startup "Ready on Launch" pipeline: sync catalog -> prepare runtime/env -> install required/auto_start -> start daemons.
    pub async fn run_preflight(&self) -> Result<()> {
        self.set_bootstrap(true, "sync", 0, 1, "正在同步团队系统清单...")
            .await;

        if let Err(err) = self.sync_catalog().await {
            warn!(error = %err, "Preflight 同步团队清单失败");
            *self.inner.sync_error.write().await = Some(err.to_string());
            self.set_bootstrap(false, "error", 0, 1, &format!("清单同步失败: {err}"))
                .await;
            return Err(err);
        }

        let Some(catalog) = self.inner.catalog.read().await.clone() else {
            self.set_bootstrap(false, "idle", 0, 0, "暂无托管系统").await;
            return Ok(());
        };

        let ordered = topological_sort(&catalog.systems);
        let state_snapshot = self.inner.state.read().await.clone();

        let targets: Vec<CatalogSystemEntry> = ordered
            .into_iter()
            .filter(|entry| {
                let installed = state_snapshot.installed.get(&entry.id);
                entry.required
                    || entry.auto_start
                    || installed.map(|r| r.desired_running).unwrap_or(false)
            })
            .collect();

        let total = targets.len() as u32;
        if total == 0 {
            self.set_bootstrap(false, "done", 0, 0, "团队环境已就绪").await;
            return Ok(());
        }

        for (idx, entry) in targets.iter().enumerate() {
            self.set_bootstrap(
                true,
                "prepare",
                idx as u32,
                total,
                &format!("正在准备 {}...", entry.name),
            )
            .await;

            let lock = self.system_op_lock(&entry.id);
            let _guard = lock.lock().await;

            if let Err(err) = self.prepare_and_maybe_start_locked(entry, &catalog).await {
                warn!(system_id = %entry.id, error = %err, "Preflight 初始化系统失败");
                self.inner
                    .system_errors
                    .write()
                    .await
                    .insert(entry.id.clone(), format!("{err}（{}）", err.user_hint()));
                self.notify_snapshot();
            } else {
                self.inner.system_errors.write().await.remove(&entry.id);
            }
        }

        self.set_bootstrap(false, "done", total, total, "团队环境已就绪")
            .await;
        Ok(())
    }

    async fn prepare_and_maybe_start_locked(
        &self,
        entry: &CatalogSystemEntry,
        catalog: &TeamCatalog,
    ) -> Result<()> {
        let installed_ver = {
            let state = self.inner.state.read().await;
            state
                .installed
                .get(&entry.id)
                .map(|r| r.active_version.clone())
        };
        let (target_branch, branch_spec, _) = self.resolve_entry_branch(entry, catalog).await;

        let manifest = match installed_ver {
            Some(ver) if resolve_current_dir(&self.inner.paths, &entry.id).is_some() => {
                let m = self.load_manifest_for(entry, &ver, catalog).await?;
                self.run_bootstrap_hooks_locked(&entry.id, &m, catalog)
                    .await?;
                if m.kind == SystemKind::Cli {
                    self.sync_shims_for(&entry.id, &m, catalog).await?;
                }
                m
            }
            _ => {
                let m = self
                    .install_version_locked(
                        entry,
                        &branch_spec.latest_version,
                        &branch_spec.manifest_url,
                        SystemRunState::Installing,
                    )
                    .await?;
                self.activate_version_locked(entry, &m, catalog, Some(target_branch))
                    .await?;
                m
            }
        };

        let should_start = {
            let state = self.inner.state.read().await;
            entry.auto_start
                || state
                    .installed
                    .get(&entry.id)
                    .map(|r| r.desired_running)
                    .unwrap_or(false)
        };

        if manifest.kind == SystemKind::Daemon
            && should_start
            && !self.inner.supervisor.is_running(&entry.id).await
        {
            self.start_daemon_locked(&entry.id, &manifest, catalog).await?;
        }

        Ok(())
    }

    pub async fn sync_catalog(&self) -> Result<DaemonSnapshot> {
        let url = self.inner.config.read().await.registry_url.clone();
        let (catalog, offline, sync_err) = match self
            .inner
            .registry
            .fetch_catalog(&url, &self.inner.paths)
            .await
        {
            Ok(res) => res,
            Err(err) => {
                *self.inner.sync_error.write().await = Some(err.to_string());
                self.notify_snapshot();
                return Err(err);
            }
        };

        {
            let mut st = self.inner.state.write().await;
            st.last_sync_at = Some(Utc::now());
            st.last_catalog_team = Some(catalog.team.clone());
            st.save(&self.inner.paths)?;
        }

        // Cache manifests for installed versions in memory if available on disk.
        let installed_ids: Vec<(String, String)> = {
            let st = self.inner.state.read().await;
            st.installed
                .values()
                .map(|r| (r.id.clone(), r.active_version.clone()))
                .collect()
        };
        for (id, ver) in installed_ids {
            if let Ok(Some(manifest)) =
                self.inner
                    .registry
                    .load_cached_manifest(&id, &ver, &self.inner.paths)
            {
                self.inner
                    .manifests
                    .write()
                    .await
                    .insert(manifest_key(&id, &ver), manifest);
            }
        }

        *self.inner.catalog.write().await = Some(catalog);
        *self.inner.offline_mode.write().await = offline;
        *self.inner.sync_error.write().await = sync_err;
        self.notify_snapshot();
        Ok(self.snapshot().await)
    }

    pub async fn install_or_upgrade(&self, system_id: &str) -> Result<DaemonSnapshot> {
        let lock = self.system_op_lock(system_id);
        let _guard = lock.lock().await;

        let (entry, catalog) = self.require_catalog_entry(system_id).await?;
        let (target_branch, branch_spec, _) = self.resolve_entry_branch(&entry, &catalog).await;
        let had_installed = self
            .inner
            .state
            .read()
            .await
            .installed
            .contains_key(system_id);
        let busy_state = if had_installed {
            SystemRunState::Updating
        } else {
            SystemRunState::Installing
        };

        self.install_and_activate_locked(
            &entry,
            &catalog,
            &branch_spec.latest_version,
            &branch_spec.manifest_url,
            Some(target_branch),
            busy_state,
        )
        .await?;

        self.inner.system_errors.write().await.remove(system_id);
        self.notify_snapshot();
        Ok(self.snapshot().await)
    }

    pub async fn switch_branch(
        &self,
        system_id: &str,
        branch: Option<String>,
        apply: bool,
    ) -> Result<DaemonSnapshot> {
        let lock = self.system_op_lock(system_id);
        let _guard = lock.lock().await;

        let (entry, catalog) = self.require_catalog_entry(system_id).await?;
        let branches = entry.resolved_branches(&catalog.channel);

        if let Some(ref b) = branch {
            let trimmed = b.trim();
            if trimmed.is_empty() || !branches.contains_key(trimmed) {
                return Err(KitbarError::UnknownBranch {
                    system_id: system_id.to_string(),
                    branch: b.clone(),
                });
            }
            let mut cfg = self.inner.config.write().await;
            cfg.system_branches
                .insert(system_id.to_string(), trimmed.to_string());
            cfg.save(&self.inner.paths)?;
        } else {
            let mut cfg = self.inner.config.write().await;
            cfg.system_branches.remove(system_id);
            cfg.save(&self.inner.paths)?;
        }

        let (resolved_branch, branch_spec, _) = self.resolve_entry_branch(&entry, &catalog).await;
        if apply {
            let (installed_ver, installed_branch, has_current) = {
                let st = self.inner.state.read().await;
                let rec = st.installed.get(system_id);
                (
                    rec.map(|r| r.active_version.clone()),
                    rec.and_then(|r| r.active_branch.clone()),
                    resolve_current_dir(&self.inner.paths, system_id).is_some(),
                )
            };

            let need_apply = !has_current
                || installed_ver.as_deref() != Some(branch_spec.latest_version.as_str())
                || installed_branch.as_deref() != Some(resolved_branch.as_str());

            if need_apply {
                let busy_state = if installed_ver.is_some() {
                    SystemRunState::Updating
                } else {
                    SystemRunState::Installing
                };
                self.install_and_activate_locked(
                    &entry,
                    &catalog,
                    &branch_spec.latest_version,
                    &branch_spec.manifest_url,
                    Some(resolved_branch),
                    busy_state,
                )
                .await?;
            }
        }

        self.inner.system_errors.write().await.remove(system_id);
        self.notify_snapshot();
        Ok(self.snapshot().await)
    }

    pub async fn switch_version(&self, system_id: &str, version: &str) -> Result<DaemonSnapshot> {
        let lock = self.system_op_lock(system_id);
        let _guard = lock.lock().await;

        let (entry, catalog) = self.require_catalog_entry(system_id).await?;
        let target_ver = version.trim();
        let branches = entry.resolved_branches(&catalog.channel);

        let (manifest_url, target_branch) = if let Some(rel) = entry.find_release(target_ver) {
            (rel.manifest_url.clone(), Some(rel.branch.clone()))
        } else if let Some((b_name, spec)) = branches
            .iter()
            .find(|(_, spec)| spec.latest_version == target_ver)
        {
            (spec.manifest_url.clone(), Some(b_name.clone()))
        } else if self.inner.paths.release_dir(system_id, target_ver).exists() {
            (String::new(), None)
        } else {
            return Err(KitbarError::UnknownVersion {
                system_id: system_id.to_string(),
                version: version.to_string(),
            });
        };

        let had_installed = self
            .inner
            .state
            .read()
            .await
            .installed
            .contains_key(system_id);
        let busy_state = if had_installed {
            SystemRunState::Updating
        } else {
            SystemRunState::Installing
        };

        self.install_and_activate_locked(
            &entry,
            &catalog,
            target_ver,
            &manifest_url,
            target_branch,
            busy_state,
        )
        .await?;

        self.inner.system_errors.write().await.remove(system_id);
        self.notify_snapshot();
        Ok(self.snapshot().await)
    }

    pub async fn rollback(&self, system_id: &str, version: Option<String>) -> Result<DaemonSnapshot> {
        let lock = self.system_op_lock(system_id);
        let _guard = lock.lock().await;

        let (entry, catalog) = self.require_catalog_entry(system_id).await?;
        let active_ver = self
            .inner
            .state
            .read()
            .await
            .installed
            .get(system_id)
            .map(|r| r.active_version.clone())
            .ok_or_else(|| KitbarError::NotInstalled(system_id.to_string()))?;

        let target_ver = match version {
            Some(v) => v,
            None => {
                let prev_from_state = self
                    .inner
                    .state
                    .read()
                    .await
                    .installed
                    .get(system_id)
                    .and_then(|r| r.previous_version.clone())
                    .filter(|v| v != &active_ver && self.inner.paths.release_dir(system_id, v).exists());

                match prev_from_state {
                    Some(v) => v,
                    None => list_installed_versions(&self.inner.paths, system_id)
                        .into_iter()
                        .find(|v| v != &active_ver)
                        .ok_or_else(|| KitbarError::NoRollbackVersion(system_id.to_string()))?,
                }
            }
        };

        if !self.inner.paths.release_dir(system_id, &target_ver).exists() {
            return Err(KitbarError::NoRollbackVersion(system_id.to_string()));
        }

        let was_running = self.inner.supervisor.is_running(system_id).await;
        if was_running {
            self.inner.supervisor.stop_service(system_id).await?;
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        }

        let manifest = self.load_manifest_for(&entry, &target_ver, &catalog).await?;
        let target_branch = entry
            .find_release(&target_ver)
            .map(|r| r.branch.clone())
            .or_else(|| manifest.branch.clone());
        self.activate_version_locked(&entry, &manifest, &catalog, target_branch)
            .await?;

        if manifest.kind == SystemKind::Daemon && (was_running || entry.auto_start) {
            self.start_daemon_locked(system_id, &manifest, &catalog)
                .await?;
        }

        self.inner.system_errors.write().await.remove(system_id);
        self.notify_snapshot();
        Ok(self.snapshot().await)
    }

    pub async fn start_system(&self, system_id: &str) -> Result<DaemonSnapshot> {
        let lock = self.system_op_lock(system_id);
        let _guard = lock.lock().await;

        let (entry, catalog) = self.require_catalog_entry(system_id).await?;
        let (target_branch, branch_spec, _) = self.resolve_entry_branch(&entry, &catalog).await;
        let active_ver = match self
            .inner
            .state
            .read()
            .await
            .installed
            .get(system_id)
            .map(|r| r.active_version.clone())
        {
            Some(v) if resolve_current_dir(&self.inner.paths, system_id).is_some() => v,
            _ => {
                let m = self
                    .install_version_locked(
                        &entry,
                        &branch_spec.latest_version,
                        &branch_spec.manifest_url,
                        SystemRunState::Installing,
                    )
                    .await?;
                self.activate_version_locked(&entry, &m, &catalog, Some(target_branch))
                    .await?;
                m.version
            }
        };

        let manifest = self.load_manifest_for(&entry, &active_ver, &catalog).await?;
        self.run_bootstrap_hooks_locked(system_id, &manifest, &catalog)
            .await?;

        if manifest.kind == SystemKind::Daemon {
            {
                let mut st = self.inner.state.write().await;
                if let Some(rec) = st.installed.get_mut(system_id) {
                    rec.desired_running = true;
                    rec.updated_at = Utc::now();
                }
                st.save(&self.inner.paths)?;
            }
            self.start_daemon_locked(system_id, &manifest, &catalog)
                .await?;
        } else if manifest.kind == SystemKind::Cli {
            self.sync_shims_for(system_id, &manifest, &catalog).await?;
        }

        self.inner.system_errors.write().await.remove(system_id);
        self.notify_snapshot();
        Ok(self.snapshot().await)
    }

    pub async fn stop_system(&self, system_id: &str) -> Result<DaemonSnapshot> {
        let lock = self.system_op_lock(system_id);
        let _guard = lock.lock().await;

        self.inner.supervisor.stop_service(system_id).await?;
        {
            let mut st = self.inner.state.write().await;
            if let Some(rec) = st.installed.get_mut(system_id) {
                rec.desired_running = false;
                rec.updated_at = Utc::now();
                st.save(&self.inner.paths)?;
            }
        }
        self.notify_snapshot();
        Ok(self.snapshot().await)
    }

    pub async fn restart_system(&self, system_id: &str) -> Result<DaemonSnapshot> {
        self.stop_system(system_id).await?;
        self.start_system(system_id).await
    }

    pub async fn read_logs(&self, system_id: &str, lines: usize) -> Result<ReadLogsResponse> {
        let log_lines = self
            .inner
            .supervisor
            .read_recent_logs(system_id, lines.clamp(1, 2000))
            .await;
        Ok(ReadLogsResponse {
            system_id: system_id.to_string(),
            log_path: self
                .inner
                .paths
                .service_log_file(system_id)
                .to_string_lossy()
                .to_string(),
            lines: log_lines,
        })
    }

    pub async fn run_doctor(&self) -> DoctorReport {
        let cfg = self.inner.config.read().await.clone();
        let offline = *self.inner.offline_mode.read().await;
        let sync_err = self.inner.sync_error.read().await.clone();
        let catalog = self.inner.catalog.read().await.clone();
        let telemetry = self.inner.supervisor.telemetry_snapshot().await;
        let ports = self.collect_declared_ports(catalog.as_ref()).await;

        run_doctor(
            &self.inner.paths,
            &cfg.registry_url,
            offline,
            sync_err.as_deref(),
            catalog.as_ref(),
            &telemetry,
            &ports,
        )
    }

    pub async fn fix_doctor(&self, check_id: Option<String>) -> Result<DoctorReport> {
        let target = check_id.as_deref();
        if target.is_none() || target == Some("registry") {
            if let Err(err) = self.sync_catalog().await {
                warn!(error = %err, "环境体检修复: 同步 Registry 失败");
            }
        }
        if target.is_none() || target == Some("path_shim") {
            if let Err(err) = apply_path_shim_fix(&self.inner.paths) {
                warn!(error = %err, "环境体检修复: 注入 CLI PATH 失败");
            }
        }
        if target.is_none() || target == Some("runtime_base") {
            if let Some(catalog) = self.inner.catalog.read().await.clone() {
                for entry in catalog
                    .systems
                    .iter()
                    .filter(|s| s.kind == SystemKind::Runtime)
                {
                    let lock = self.system_op_lock(&entry.id);
                    let _guard = lock.lock().await;
                    if let Err(err) = self.prepare_and_maybe_start_locked(entry, &catalog).await {
                        warn!(system_id = %entry.id, error = %err, "环境体检修复: 准备研发底座失败");
                    }
                }
            }
        }
        Ok(self.run_doctor().await)
    }

    pub async fn update_settings(&self, params: UpdateSettingsParams) -> Result<DaemonSnapshot> {
        let mut registry_changed = false;
        let mut channel_changed = false;
        {
            let mut cfg = self.inner.config.write().await;
            if let Some(url) = params.registry_url {
                let trimmed = url.trim().to_string();
                if !trimmed.is_empty() && trimmed != cfg.registry_url {
                    cfg.registry_url = trimmed;
                    registry_changed = true;
                }
            }
            if let Some(ch) = params.channel {
                let trimmed = ch.trim().to_string();
                if !trimmed.is_empty() && trimmed != cfg.channel {
                    cfg.channel = trimmed;
                    channel_changed = true;
                }
            }
            if let Some(keep) = params.keep_daemon_on_quit {
                cfg.keep_daemon_on_quit = keep;
            }
            cfg.save(&self.inner.paths)?;
        }

        if registry_changed || channel_changed {
            let _ = self.sync_catalog().await;
        } else {
            self.notify_snapshot();
        }
        Ok(self.snapshot().await)
    }

    pub async fn diagnostics_text(&self) -> String {
        let snap = self.snapshot().await;
        let doc = self.run_doctor().await;
        let mut out = String::new();
        out.push_str(&format!(
            "=== Kitbar 诊断摘要 ===\n团队: {} ({})\nRegistry: {} (离线降级: {})\nKITBAR_HOME: {}\n总体状态: {:?}\n\n[环境体检]\n",
            snap.team, snap.channel, snap.registry_url, snap.offline_mode, snap.kitbar_home, snap.overall
        ));
        for chk in &doc.checks {
            out.push_str(&format!("- [{:?}] {}: {}\n", chk.status, chk.title, chk.detail));
        }
        out.push_str("\n[系统列表]\n");
        for sys in &snap.systems {
            out.push_str(&format!(
                "- {} ({:?}) | 分支={} | 状态={:?} | 当前={} | 最新={} | PID={:?} | 错误={:?}\n",
                sys.id,
                sys.kind,
                sys.active_branch,
                sys.state,
                sys.installed_version.as_deref().unwrap_or("未安装"),
                sys.latest_version,
                sys.pid,
                sys.last_error
            ));
        }
        out
    }

    pub async fn snapshot(&self) -> DaemonSnapshot {
        let cfg = self.inner.config.read().await.clone();
        let st = self.inner.state.read().await.clone();
        let catalog = self.inner.catalog.read().await.clone();
        let manifests = self.inner.manifests.read().await.clone();
        let offline = *self.inner.offline_mode.read().await;
        let sync_err = self.inner.sync_error.read().await.clone();
        let bootstrap = self.inner.bootstrap.read().await.clone();
        let busy = self.inner.busy_systems.read().await.clone();
        let sys_errors = self.inner.system_errors.read().await.clone();
        let telemetry = self.inner.supervisor.telemetry_snapshot().await;

        let mut views = Vec::new();
        if let Some(cat) = &catalog {
            for entry in &cat.systems {
                views.push(self.build_system_view(
                    entry,
                    cat,
                    &cfg,
                    &st,
                    &manifests,
                    &busy,
                    &sys_errors,
                    &telemetry,
                ));
            }
        }

        let overall = compute_overall_health(&bootstrap, offline, &views);
        let available_channels = collect_available_channels(catalog.as_ref(), &cfg);
        let effective_channel = if !cfg.channel.trim().is_empty() {
            cfg.channel.clone()
        } else {
            catalog
                .as_ref()
                .map(|c| c.channel.clone())
                .unwrap_or_else(|| "stable".to_string())
        };

        DaemonSnapshot {
            protocol_version: PROTOCOL_VERSION,
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            team: catalog
                .as_ref()
                .map(|c| c.team.clone())
                .or(st.last_catalog_team)
                .unwrap_or_else(|| "未连接团队".to_string()),
            channel: effective_channel,
            available_channels,
            registry_url: cfg.registry_url,
            kitbar_home: self.inner.paths.root.to_string_lossy().to_string(),
            bin_dir: self.inner.paths.bin_dir().to_string_lossy().to_string(),
            keep_daemon_on_quit: cfg.keep_daemon_on_quit,
            offline_mode: offline,
            overall,
            last_sync_at: st.last_sync_at,
            sync_error: sync_err,
            bootstrap,
            systems: views,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_system_view(
        &self,
        entry: &CatalogSystemEntry,
        catalog: &TeamCatalog,
        cfg: &KitbarConfig,
        st: &KitbarState,
        manifests: &HashMap<String, SystemManifest>,
        busy: &HashMap<String, SystemRunState>,
        sys_errors: &HashMap<String, String>,
        telemetry: &HashMap<String, RuntimeTelemetry>,
    ) -> SystemStatusView {
        let rec = st.installed.get(&entry.id);
        let installed_ver = rec.map(|r| r.active_version.clone());
        let current_dir = resolve_current_dir(&self.inner.paths, &entry.id);
        let is_installed = installed_ver.is_some() && current_dir.is_some();

        let manifest = installed_ver
            .as_deref()
            .and_then(|v| manifests.get(&manifest_key(&entry.id, v)));

        let dev_ovr = cfg.dev_override.get(&entry.id).filter(|d| d.enabled);
        let tel = telemetry.get(&entry.id);
        let err_from_engine = sys_errors.get(&entry.id).cloned();

        let state = if let Some(busy_st) = busy.get(&entry.id) {
            *busy_st
        } else if let Some(tel_st) = tel.and_then(|t| t.state) {
            tel_st
        } else if err_from_engine.is_some() {
            SystemRunState::Error
        } else if !is_installed && dev_ovr.is_none() {
            SystemRunState::NotInstalled
        } else {
            match entry.kind {
                SystemKind::Daemon => SystemRunState::Stopped,
                SystemKind::Cli | SystemKind::Runtime => SystemRunState::Ready,
            }
        };

        let ports = if let Some(ovr) = dev_ovr {
            ovr.ports.clone()
        } else {
            manifest
                .and_then(|m| m.service.as_ref())
                .map(|s| s.ports.clone())
                .unwrap_or_default()
        };

        let uptime_secs = tel
            .and_then(|t| t.started_at)
            .map(|started| started.elapsed().as_secs());

        let shims = manifest
            .map(|m| m.shims.iter().map(|s| s.name.clone()).collect())
            .unwrap_or_default();

        let env_keys = match entry.kind {
            SystemKind::Runtime => {
                let mut keys: Vec<String> = catalog.shared_env.keys().cloned().collect();
                if let Some(m) = manifest {
                    keys.extend(m.env_exports.keys().cloned());
                }
                keys.sort();
                keys.dedup();
                keys
            }
            _ => manifest
                .map(|m| m.env.keys().cloned().collect())
                .unwrap_or_default(),
        };

        let actions = manifest.map(|m| m.actions.clone()).unwrap_or_default();
        let cached_versions = list_installed_versions(&self.inner.paths, &entry.id);

        let system_override = cfg.system_branches.get(&entry.id).map(|s| s.as_str());
        let (active_branch, active_spec, branch_overridden) =
            entry.resolve_branch(&catalog.channel, &cfg.channel, system_override);
        let default_branch_name = entry.default_branch_name(&catalog.channel);
        let resolved_branches = entry.resolved_branches(&catalog.channel);

        let installed_branch = rec.and_then(|r| r.active_branch.clone()).or_else(|| {
            installed_ver.as_deref().and_then(|ver| {
                entry
                    .find_release(ver)
                    .map(|rel| rel.branch.clone())
                    .or_else(|| manifest.and_then(|m| m.branch.clone()))
            })
        });

        let latest_version = active_spec.latest_version.clone();
        let min_supported_version = active_spec
            .min_supported_version
            .clone()
            .or_else(|| entry.min_supported_version.clone());

        let update_available = is_update_available(installed_ver.as_deref(), &latest_version);
        let branch_sync_needed = installed_ver.is_some()
            && installed_ver.as_deref() != Some(latest_version.as_str())
            && installed_branch.as_deref() != Some(active_branch.as_str());

        let mut branches: Vec<BranchSummaryView> = resolved_branches
            .iter()
            .map(|(name, spec)| {
                let label = spec
                    .label
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| default_branch_label(name));
                let stability = spec
                    .stability
                    .clone()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or_else(|| default_branch_stability(name));
                BranchSummaryView {
                    name: name.clone(),
                    label,
                    description: spec.description.clone(),
                    stability,
                    latest_version: spec.latest_version.clone(),
                    min_supported_version: spec.min_supported_version.clone(),
                    is_default: name == &default_branch_name,
                    is_active: name == &active_branch,
                }
            })
            .collect();
        branches.sort_by(|a, b| {
            branch_sort_rank(&a.name, a.is_default)
                .cmp(&branch_sort_rank(&b.name, b.is_default))
                .then_with(|| a.name.cmp(&b.name))
        });

        let releases = build_release_entries(
            entry,
            &resolved_branches,
            installed_ver.as_deref(),
            &cached_versions,
            manifests,
            &self.inner.paths,
        );

        let installed_release_notes = installed_ver.as_deref().and_then(|ver| {
            releases
                .iter()
                .find(|r| r.version == ver)
                .and_then(|r| r.release_notes.clone())
                .or_else(|| manifest.and_then(|m| m.release_notes.as_ref()).map(Into::into))
        });

        let latest_release_notes = releases
            .iter()
            .find(|r| r.version == latest_version)
            .and_then(|r| r.release_notes.clone())
            .or_else(|| {
                manifests
                    .get(&manifest_key(&entry.id, &latest_version))
                    .and_then(|m| m.release_notes.as_ref())
                    .map(Into::into)
            });

        SystemStatusView {
            id: entry.id.clone(),
            name: entry.name.clone(),
            description: entry.description.clone(),
            kind: entry.kind,
            state,
            installed_version: installed_ver.clone(),
            latest_version,
            min_supported_version,
            available_versions: cached_versions,
            active_branch,
            installed_branch,
            branch_overridden,
            branch_sync_needed,
            branches,
            releases,
            installed_release_notes,
            latest_release_notes,
            update_available,
            below_min_supported: is_below_min_version(
                installed_ver.as_deref(),
                active_spec
                    .min_supported_version
                    .as_deref()
                    .or(entry.min_supported_version.as_deref()),
            ),
            auto_start: entry.auto_start,
            required: entry.required,
            dev_override: dev_ovr.is_some(),
            pid: tel.and_then(|t| t.pid),
            ports,
            uptime_secs,
            health_detail: tel.and_then(|t| t.health_detail.clone()),
            last_error: err_from_engine.or_else(|| tel.and_then(|t| t.last_error.clone())),
            current_dir: current_dir.map(|p| p.to_string_lossy().to_string()),
            data_dir: self
                .inner
                .paths
                .data_dir(&entry.id)
                .to_string_lossy()
                .to_string(),
            shims,
            env_keys,
            actions,
        }
    }

    pub async fn shutdown(&self) {
        info!("正在优雅关闭全部 Kitbar 托管服务...");
        self.inner.supervisor.stop_all().await;
        self.inner.shutdown_notify.notify_waiters();
    }

    async fn require_catalog_entry(
        &self,
        system_id: &str,
    ) -> Result<(CatalogSystemEntry, TeamCatalog)> {
        if self.inner.catalog.read().await.is_none() {
            let _ = self.sync_catalog().await;
        }
        let catalog = self
            .inner
            .catalog
            .read()
            .await
            .clone()
            .ok_or_else(|| KitbarError::UnknownSystem(system_id.to_string()))?;
        let entry = catalog
            .systems
            .iter()
            .find(|s| s.id == system_id)
            .cloned()
            .ok_or_else(|| KitbarError::UnknownSystem(system_id.to_string()))?;
        Ok((entry, catalog))
    }

    async fn resolve_entry_branch(
        &self,
        entry: &CatalogSystemEntry,
        catalog: &TeamCatalog,
    ) -> (String, kitbar_protocol::manifest::CatalogBranchSpec, bool) {
        let cfg = self.inner.config.read().await;
        let system_ovr = cfg.system_branches.get(&entry.id).map(|s| s.as_str());
        entry.resolve_branch(&catalog.channel, &cfg.channel, system_ovr)
    }

    async fn install_and_activate_locked(
        &self,
        entry: &CatalogSystemEntry,
        catalog: &TeamCatalog,
        target_version: &str,
        manifest_url: &str,
        target_branch: Option<String>,
        busy_state: SystemRunState,
    ) -> Result<()> {
        let system_id = &entry.id;
        let was_running = self.inner.supervisor.is_running(system_id).await;

        let manifest = if self.inner.paths.release_dir(system_id, target_version).exists() {
            if let Ok(m) = self.load_manifest_for(entry, target_version, catalog).await {
                m
            } else {
                self.install_version_locked(entry, target_version, manifest_url, busy_state)
                    .await?
            }
        } else {
            self.install_version_locked(entry, target_version, manifest_url, busy_state)
                .await?
        };

        if was_running {
            self.inner.supervisor.stop_service(system_id).await?;
            // Give OS socket time to cleanly release if needed.
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        }

        self.activate_version_locked(entry, &manifest, catalog, target_branch)
            .await?;

        if manifest.kind == SystemKind::Daemon && (was_running || entry.auto_start) {
            self.start_daemon_locked(system_id, &manifest, catalog)
                .await?;
        }

        let max_keep = self.inner.config.read().await.max_retained_versions;
        let _ = gc_old_releases(&self.inner.paths, system_id, &manifest.version, max_keep);
        Ok(())
    }

    async fn load_manifest_for(
        &self,
        entry: &CatalogSystemEntry,
        version: &str,
        catalog: &TeamCatalog,
    ) -> Result<SystemManifest> {
        let key = manifest_key(&entry.id, version);
        if let Some(cached) = self.inner.manifests.read().await.get(&key).cloned() {
            return Ok(cached);
        }
        if let Some(disk_cached) =
            self.inner
                .registry
                .load_cached_manifest(&entry.id, version, &self.inner.paths)?
        {
            self.inner
                .manifests
                .write()
                .await
                .insert(key, disk_cached.clone());
            return Ok(disk_cached);
        }
        let manifest_url = entry
            .find_manifest_url(version, &catalog.channel)
            .unwrap_or_else(|| entry.manifest_url.replace(&entry.latest_version, version));
        let manifest = self
            .inner
            .registry
            .fetch_manifest(&entry.id, version, &manifest_url, &self.inner.paths)
            .await?;
        self.inner
            .manifests
            .write()
            .await
            .insert(key, manifest.clone());
        Ok(manifest)
    }

    async fn install_version_locked(
        &self,
        entry: &CatalogSystemEntry,
        version: &str,
        manifest_url: &str,
        busy_state: SystemRunState,
    ) -> Result<SystemManifest> {
        self.inner
            .busy_systems
            .write()
            .await
            .insert(entry.id.clone(), busy_state);
        self.notify_snapshot();

        let res: Result<SystemManifest> = async {
            let effective_url = if manifest_url.trim().is_empty() {
                &entry.manifest_url
            } else {
                manifest_url
            };
            let manifest = self
                .inner
                .registry
                .fetch_manifest(&entry.id, version, effective_url, &self.inner.paths)
                .await?;
            self.inner
                .manifests
                .write()
                .await
                .insert(manifest_key(&entry.id, version), manifest.clone());

            let artifact = select_artifact(&manifest)?;
            let ext = if artifact.url.to_ascii_lowercase().ends_with(".zip") {
                "zip"
            } else {
                "tar.gz"
            };
            let archive_path = self
                .inner
                .paths
                .downloads_cache_dir()
                .join(format!("{}-{}.{ext}", entry.id, version));
            self.inner
                .registry
                .download_and_verify(artifact, &archive_path)
                .await?;
            install_release(&self.inner.paths, &manifest, &archive_path)?;
            Ok(manifest)
        }
        .await;

        self.inner.busy_systems.write().await.remove(&entry.id);
        self.notify_snapshot();
        res
    }

    async fn activate_version_locked(
        &self,
        entry: &CatalogSystemEntry,
        manifest: &SystemManifest,
        catalog: &TeamCatalog,
        branch: Option<String>,
    ) -> Result<()> {
        switch_current(&self.inner.paths, &entry.id, &manifest.version)?;
        {
            let mut st = self.inner.state.write().await;
            let prev = st
                .installed
                .get(&entry.id)
                .map(|r| r.active_version.clone())
                .filter(|v| v != &manifest.version);
            let old_hooks = st
                .installed
                .get(&entry.id)
                .map(|r| r.completed_once_hooks.clone())
                .unwrap_or_default();
            let desired = st
                .installed
                .get(&entry.id)
                .map(|r| r.desired_running)
                .unwrap_or(entry.auto_start);
            let active_branch = branch
                .or_else(|| manifest.branch.clone())
                .or_else(|| entry.find_release(&manifest.version).map(|r| r.branch.clone()));

            st.installed.insert(
                entry.id.clone(),
                InstalledSystemRecord {
                    id: entry.id.clone(),
                    active_version: manifest.version.clone(),
                    active_branch,
                    previous_version: prev,
                    completed_once_hooks: old_hooks,
                    desired_running: desired,
                    updated_at: Utc::now(),
                },
            );
            st.save(&self.inner.paths)?;
        }

        self.run_bootstrap_hooks_locked(&entry.id, manifest, catalog)
            .await?;

        if manifest.kind == SystemKind::Cli {
            self.sync_shims_for(&entry.id, manifest, catalog).await?;
        }
        Ok(())
    }

    async fn run_bootstrap_hooks_locked(
        &self,
        system_id: &str,
        manifest: &SystemManifest,
        catalog: &TeamCatalog,
    ) -> Result<()> {
        if manifest.bootstrap.is_empty() {
            return Ok(());
        }
        let current_dir = resolve_current_dir(&self.inner.paths, system_id)
            .ok_or_else(|| KitbarError::NotInstalled(system_id.to_string()))?;
        let data_dir = self.inner.paths.data_dir(system_id);
        let (mut env, extra_paths) = self
            .build_effective_env(system_id, manifest, catalog, &current_dir, &data_dir)
            .await;
        prepend_path_env(&mut env, &extra_paths);
        let log_path = self.inner.paths.logs_dir(system_id).join("bootstrap.log");

        for hook in &manifest.bootstrap {
            let hook_key = format!("{}@{}", hook.id, manifest.version);
            if hook.run_once_per_version {
                let done = self
                    .inner
                    .state
                    .read()
                    .await
                    .installed
                    .get(system_id)
                    .map(|r| r.completed_once_hooks.contains(&hook_key))
                    .unwrap_or(false);
                if done {
                    continue;
                }
            }

            let expanded_args: Vec<String> = hook
                .args
                .iter()
                .map(|a| expand_vars(a, &data_dir, &current_dir, &self.inner.paths.bin_dir()))
                .collect();
            let expanded_cmd =
                expand_vars(&hook.command, &data_dir, &current_dir, &self.inner.paths.bin_dir());

            run_bootstrap_hook(&current_dir, &expanded_cmd, &expanded_args, &env, &log_path)
                .await?;

            if hook.run_once_per_version {
                let mut st = self.inner.state.write().await;
                if let Some(rec) = st.installed.get_mut(system_id) {
                    if !rec.completed_once_hooks.contains(&hook_key) {
                        rec.completed_once_hooks.push(hook_key);
                        st.save(&self.inner.paths)?;
                    }
                }
            }
        }
        Ok(())
    }

    async fn sync_shims_for(
        &self,
        system_id: &str,
        manifest: &SystemManifest,
        catalog: &TeamCatalog,
    ) -> Result<()> {
        let current_dir = resolve_current_dir(&self.inner.paths, system_id)
            .ok_or_else(|| KitbarError::NotInstalled(system_id.to_string()))?;
        let data_dir = self.inner.paths.data_dir(system_id);
        let (env, extra_paths) = self
            .build_effective_env(system_id, manifest, catalog, &current_dir, &data_dir)
            .await;
        sync_cli_shims(&self.inner.paths, manifest, &current_dir, &env, &extra_paths)?;
        Ok(())
    }

    async fn start_daemon_locked(
        &self,
        system_id: &str,
        manifest: &SystemManifest,
        catalog: &TeamCatalog,
    ) -> Result<()> {
        let dev_ovr = self
            .inner
            .config
            .read()
            .await
            .dev_override
            .get(system_id)
            .filter(|d| d.enabled)
            .cloned();

        let data_dir = self.inner.paths.data_dir(system_id);
        std::fs::create_dir_all(&data_dir)?;

        let launch = if let Some(ovr) = dev_ovr {
            let work_dir = PathBuf::from(&ovr.work_dir);
            let (mut env, extra_paths) = self
                .build_effective_env(system_id, manifest, catalog, &work_dir, &data_dir)
                .await;
            for (k, v) in ovr.env {
                env.insert(k, v);
            }
            prepend_path_env(&mut env, &extra_paths);
            let spec = manifest.service.as_ref();
            LaunchServiceConfig {
                system_id: system_id.to_string(),
                work_dir,
                command: ovr.command,
                args: ovr.args,
                env,
                ports: if ovr.ports.is_empty() {
                    spec.map(|s| s.ports.clone()).unwrap_or_default()
                } else {
                    ovr.ports
                },
                graceful_shutdown_ms: spec.map(|s| s.graceful_shutdown_ms).unwrap_or(5000),
                restart_policy: spec.map(|s| s.restart_policy.clone()).unwrap_or_default(),
                healthcheck: spec.and_then(|s| s.healthcheck.clone()),
            }
        } else {
            let current_dir = resolve_current_dir(&self.inner.paths, system_id)
                .ok_or_else(|| KitbarError::NotInstalled(system_id.to_string()))?;
            let svc = manifest
                .service
                .as_ref()
                .ok_or_else(|| KitbarError::Process(format!("{system_id} 缺少 service 定义")))?;
            let (mut env, extra_paths) = self
                .build_effective_env(system_id, manifest, catalog, &current_dir, &data_dir)
                .await;
            prepend_path_env(&mut env, &extra_paths);
            let expanded_args = svc
                .args
                .iter()
                .map(|a| expand_vars(a, &data_dir, &current_dir, &self.inner.paths.bin_dir()))
                .collect();
            LaunchServiceConfig {
                system_id: system_id.to_string(),
                work_dir: current_dir,
                command: svc.command.clone(),
                args: expanded_args,
                env,
                ports: svc.ports.clone(),
                graceful_shutdown_ms: svc.graceful_shutdown_ms,
                restart_policy: svc.restart_policy.clone(),
                healthcheck: svc.healthcheck.clone(),
            }
        };

        self.inner.supervisor.start_service(launch).await
    }

    async fn build_effective_env(
        &self,
        _system_id: &str,
        manifest: &SystemManifest,
        catalog: &TeamCatalog,
        current_dir: &Path,
        data_dir: &Path,
    ) -> (BTreeMap<String, String>, Vec<PathBuf>) {
        let bin_dir = self.inner.paths.bin_dir();
        let mut env = BTreeMap::new();
        let mut extra_paths = vec![bin_dir.clone()];

        for (k, v) in &catalog.shared_env {
            env.insert(k.clone(), expand_vars(v, data_dir, current_dir, &bin_dir));
        }

        // Inject exports from all installed runtime systems.
        let st = self.inner.state.read().await.clone();
        let manifests_guard = self.inner.manifests.read().await;
        for entry in catalog
            .systems
            .iter()
            .filter(|s| s.kind == SystemKind::Runtime)
        {
            if let Some(rec) = st.installed.get(&entry.id) {
                if let Some(rt_current) = resolve_current_dir(&self.inner.paths, &entry.id) {
                    let rt_data = self.inner.paths.data_dir(&entry.id);
                    if let Some(rt_manifest) =
                        manifests_guard.get(&manifest_key(&entry.id, &rec.active_version))
                    {
                        for (k, v) in &rt_manifest.env_exports {
                            env.insert(
                                k.clone(),
                                expand_vars(v, &rt_data, &rt_current, &bin_dir),
                            );
                        }
                        for p in &rt_manifest.path_exports {
                            extra_paths.push(resolve_rel_path(&rt_current, p));
                        }
                    }
                }
            }
        }
        drop(manifests_guard);

        for (k, v) in &manifest.env_exports {
            env.insert(k.clone(), expand_vars(v, data_dir, current_dir, &bin_dir));
        }
        for p in &manifest.path_exports {
            let resolved = resolve_rel_path(current_dir, p);
            if !extra_paths.contains(&resolved) {
                extra_paths.push(resolved);
            }
        }
        for (k, v) in &manifest.env {
            env.insert(k.clone(), expand_vars(v, data_dir, current_dir, &bin_dir));
        }
        env.insert(
            "KITBAR_HOME".into(),
            self.inner.paths.root.to_string_lossy().to_string(),
        );
        env.insert(
            "KITBAR_DATA_DIR".into(),
            data_dir.to_string_lossy().to_string(),
        );
        env.insert(
            "KITBAR_SYSTEM_CURRENT".into(),
            current_dir.to_string_lossy().to_string(),
        );
        env.insert(
            "KITBAR_BIN_DIR".into(),
            bin_dir.to_string_lossy().to_string(),
        );

        (env, extra_paths)
    }

    async fn collect_declared_ports(&self, catalog: Option<&TeamCatalog>) -> Vec<(String, Vec<u16>)> {
        let Some(cat) = catalog else {
            return Vec::new();
        };
        let st = self.inner.state.read().await;
        let manifests = self.inner.manifests.read().await;
        let mut out = Vec::new();
        for entry in &cat.systems {
            if let Some(rec) = st.installed.get(&entry.id) {
                if let Some(m) = manifests.get(&manifest_key(&entry.id, &rec.active_version)) {
                    if let Some(svc) = &m.service {
                        if !svc.ports.is_empty() {
                            out.push((entry.id.clone(), svc.ports.clone()));
                        }
                    }
                }
            }
        }
        out
    }
}

fn manifest_key(id: &str, version: &str) -> String {
    format!("{id}@{version}")
}

fn default_branch_label(name: &str) -> String {
    match name {
        "stable" => "稳定版".to_string(),
        "beta" => "体验版".to_string(),
        "nightly" | "canary" => "预览版".to_string(),
        other => other.to_string(),
    }
}

fn default_branch_stability(name: &str) -> String {
    match name {
        "stable" => "stable".to_string(),
        "beta" => "beta".to_string(),
        "nightly" | "canary" => "preview".to_string(),
        _ => "feature".to_string(),
    }
}

fn branch_sort_rank(name: &str, is_default: bool) -> u8 {
    if is_default {
        return 0;
    }
    match name {
        "stable" => 1,
        "beta" => 2,
        _ => 3,
    }
}

fn collect_available_channels(catalog: Option<&TeamCatalog>, cfg: &KitbarConfig) -> Vec<String> {
    let mut channels = Vec::new();
    let mut push_unique = |ch: &str| {
        let trimmed = ch.trim();
        if !trimmed.is_empty() && !channels.iter().any(|c| c == trimmed) {
            channels.push(trimmed.to_string());
        }
    };

    if let Some(cat) = catalog {
        for ch in &cat.available_channels {
            push_unique(ch);
        }
        push_unique(&cat.channel);
        for sys in &cat.systems {
            for b in sys.branches.keys() {
                push_unique(b);
            }
        }
    }
    push_unique(&cfg.channel);
    if channels.is_empty() {
        channels.push("stable".to_string());
    }
    channels
}

fn load_manifest_notes_hint(
    system_id: &str,
    version: &str,
    manifests: &HashMap<String, SystemManifest>,
    paths: &KitbarPaths,
) -> (Option<ReleaseNotes>, Option<chrono::DateTime<Utc>>, Option<String>) {
    if let Some(m) = manifests.get(&manifest_key(system_id, version)) {
        return (m.release_notes.clone(), m.published_at, m.branch.clone());
    }
    let cache_path = paths.cached_manifest_file(system_id, version);
    if let Ok(raw) = std::fs::read_to_string(cache_path) {
        if let Ok(m) = serde_json::from_str::<SystemManifest>(&raw) {
            return (m.release_notes, m.published_at, m.branch);
        }
    }
    (None, None, None)
}

fn build_release_entries(
    entry: &CatalogSystemEntry,
    resolved_branches: &BTreeMap<String, kitbar_protocol::manifest::CatalogBranchSpec>,
    installed_ver: Option<&str>,
    cached_versions: &[String],
    manifests: &HashMap<String, SystemManifest>,
    paths: &KitbarPaths,
) -> Vec<ReleaseEntryView> {
    let cached_set: HashSet<&str> = cached_versions.iter().map(|s| s.as_str()).collect();
    let latest_on_branch_set: HashSet<(&str, &str)> = resolved_branches
        .iter()
        .map(|(b, s)| (b.as_str(), s.latest_version.as_str()))
        .collect();

    let mut seen = HashSet::new();
    let mut items = Vec::new();

    for rel in &entry.releases {
        if !seen.insert(rel.version.clone()) {
            continue;
        }
        let (fallback_notes, fallback_pub, _) =
            load_manifest_notes_hint(&entry.id, &rel.version, manifests, paths);
        let notes = rel.release_notes.as_ref().or(fallback_notes.as_ref());
        items.push(ReleaseEntryView {
            version: rel.version.clone(),
            branch: rel.branch.clone(),
            published_at: rel.published_at.or(fallback_pub),
            is_installed: installed_ver == Some(rel.version.as_str()),
            is_cached: cached_set.contains(rel.version.as_str()),
            is_latest_on_branch: latest_on_branch_set
                .contains(&(rel.branch.as_str(), rel.version.as_str())),
            yanked: rel.yanked,
            release_notes: notes.map(Into::into),
        });
    }

    for (branch_name, spec) in resolved_branches {
        if !seen.insert(spec.latest_version.clone()) {
            continue;
        }
        let (notes, published_at, _) =
            load_manifest_notes_hint(&entry.id, &spec.latest_version, manifests, paths);
        items.push(ReleaseEntryView {
            version: spec.latest_version.clone(),
            branch: branch_name.clone(),
            published_at,
            is_installed: installed_ver == Some(spec.latest_version.as_str()),
            is_cached: cached_set.contains(spec.latest_version.as_str()),
            is_latest_on_branch: true,
            yanked: false,
            release_notes: notes.as_ref().map(Into::into),
        });
    }

    for cached_ver in cached_versions {
        if !seen.insert(cached_ver.clone()) {
            continue;
        }
        let (notes, published_at, m_branch) =
            load_manifest_notes_hint(&entry.id, cached_ver, manifests, paths);
        let branch = m_branch.unwrap_or_else(|| "stable".to_string());
        items.push(ReleaseEntryView {
            version: cached_ver.clone(),
            branch: branch.clone(),
            published_at,
            is_installed: installed_ver == Some(cached_ver.as_str()),
            is_cached: true,
            is_latest_on_branch: latest_on_branch_set
                .contains(&(branch.as_str(), cached_ver.as_str())),
            yanked: false,
            release_notes: notes.as_ref().map(Into::into),
        });
    }

    items.sort_by(|a, b| match (b.published_at, a.published_at) {
        (Some(tb), Some(ta)) if tb != ta => tb.cmp(&ta),
        _ => match (parse_semver(&b.version), parse_semver(&a.version)) {
            (Some(vb), Some(va)) => vb.cmp(&va),
            _ => b.version.cmp(&a.version),
        },
    });
    items
}

fn expand_vars(raw: &str, data_dir: &Path, current_dir: &Path, bin_dir: &Path) -> String {
    raw.replace("${KITBAR_DATA_DIR}", &data_dir.to_string_lossy())
        .replace("${KITBAR_SYSTEM_CURRENT}", &current_dir.to_string_lossy())
        .replace("${KITBAR_BIN_DIR}", &bin_dir.to_string_lossy())
}

fn prepend_path_env(env: &mut BTreeMap<String, String>, extra_paths: &[PathBuf]) {
    let all = crate::env::merge_path_entries(extra_paths);
    if let Ok(joined) = std::env::join_paths(all) {
        env.insert("PATH".into(), joined.to_string_lossy().to_string());
    }
}

fn compute_overall_health(
    bootstrap: &BootstrapProgress,
    offline: bool,
    systems: &[SystemStatusView],
) -> OverallHealth {
    if systems
        .iter()
        .any(|s| s.state == SystemRunState::Error || s.state == SystemRunState::Degraded)
    {
        return OverallHealth::Error;
    }
    if bootstrap.active
        || systems.iter().any(|s| {
            matches!(
                s.state,
                SystemRunState::Installing | SystemRunState::Updating | SystemRunState::Starting
            )
        })
    {
        return OverallHealth::Busy;
    }
    if offline
        || systems
            .iter()
            .any(|s| s.update_available || s.below_min_supported || s.branch_sync_needed)
    {
        return OverallHealth::Warning;
    }
    OverallHealth::Healthy
}

/// Topologically sort catalog entries: `runtime` systems first, respecting `depends_on`.
fn topological_sort(entries: &[CatalogSystemEntry]) -> Vec<CatalogSystemEntry> {
    let mut by_id: HashMap<String, CatalogSystemEntry> =
        entries.iter().map(|e| (e.id.clone(), e.clone())).collect();
    let mut visited = HashSet::new();
    let mut visiting = HashSet::new();
    let mut out = Vec::with_capacity(entries.len());

    // Visit runtimes first, then remaining entries.
    let mut ordered_keys: Vec<String> = entries
        .iter()
        .filter(|e| e.kind == SystemKind::Runtime)
        .map(|e| e.id.clone())
        .collect();
    ordered_keys.extend(
        entries
            .iter()
            .filter(|e| e.kind != SystemKind::Runtime)
            .map(|e| e.id.clone()),
    );

    fn dfs(
        id: &str,
        by_id: &HashMap<String, CatalogSystemEntry>,
        visited: &mut HashSet<String>,
        visiting: &mut HashSet<String>,
        out: &mut Vec<CatalogSystemEntry>,
    ) {
        if visited.contains(id) || visiting.contains(id) {
            return;
        }
        visiting.insert(id.to_string());
        if let Some(entry) = by_id.get(id) {
            for dep in &entry.depends_on {
                dfs(dep, by_id, visited, visiting, out);
            }
            visited.insert(id.to_string());
            out.push(entry.clone());
        }
        visiting.remove(id);
    }

    for id in ordered_keys {
        dfs(&id, &by_id, &mut visited, &mut visiting, &mut out);
    }
    let _ = &mut by_id;
    out
}
