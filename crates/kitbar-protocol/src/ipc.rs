use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ts_rs::TS;

use crate::manifest::{ActionType, ReleaseNotes, SystemAction, SystemKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OverallHealth {
    Healthy,
    Busy,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SystemRunState {
    NotInstalled,
    Installing,
    Stopped,
    Starting,
    Running,
    Degraded,
    Error,
    Updating,
    Ready,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapProgress {
    pub active: bool,
    pub stage: String,
    pub completed: u32,
    pub total: u32,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum DoctorStatus {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DoctorCheckItem {
    pub id: String,
    pub title: String,
    pub status: DoctorStatus,
    pub detail: String,
    pub fixable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DoctorReport {
    pub overall: DoctorStatus,
    pub checked_at: DateTime<Utc>,
    pub checks: Vec<DoctorCheckItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseNotesView {
    pub summary: String,
    pub highlights: Vec<String>,
    pub breaking_changes: Vec<String>,
    pub body: Option<String>,
    pub url: Option<String>,
}

impl From<&ReleaseNotes> for ReleaseNotesView {
    fn from(n: &ReleaseNotes) -> Self {
        Self {
            summary: n.summary.clone(),
            highlights: n.highlights.clone(),
            breaking_changes: n.breaking_changes.clone(),
            body: n.body.clone(),
            url: n.url.clone(),
        }
    }
}

impl From<ReleaseNotes> for ReleaseNotesView {
    fn from(n: ReleaseNotes) -> Self {
        Self {
            summary: n.summary,
            highlights: n.highlights,
            breaking_changes: n.breaking_changes,
            body: n.body,
            url: n.url,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BranchSummaryView {
    pub name: String,
    pub label: String,
    pub description: Option<String>,
    pub stability: String,
    pub latest_version: String,
    pub min_supported_version: Option<String>,
    pub is_default: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEntryView {
    pub version: String,
    pub branch: String,
    pub published_at: Option<DateTime<Utc>>,
    pub is_installed: bool,
    pub is_cached: bool,
    pub is_latest_on_branch: bool,
    pub yanked: bool,
    pub release_notes: Option<ReleaseNotesView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatusView {
    pub id: String,
    pub name: String,
    pub description: String,
    pub kind: SystemKind,
    pub state: SystemRunState,
    pub installed_version: Option<String>,
    pub latest_version: String,
    pub min_supported_version: Option<String>,
    pub available_versions: Vec<String>,
    pub active_branch: String,
    pub installed_branch: Option<String>,
    pub branch_overridden: bool,
    pub branch_sync_needed: bool,
    pub branches: Vec<BranchSummaryView>,
    pub releases: Vec<ReleaseEntryView>,
    pub installed_release_notes: Option<ReleaseNotesView>,
    pub latest_release_notes: Option<ReleaseNotesView>,
    pub update_available: bool,
    pub below_min_supported: bool,
    pub auto_start: bool,
    pub required: bool,
    pub dev_override: bool,
    pub pid: Option<u32>,
    pub ports: Vec<u16>,
    pub uptime_secs: Option<u64>,
    pub health_detail: Option<String>,
    pub last_error: Option<String>,
    pub current_dir: Option<String>,
    pub data_dir: String,
    pub shims: Vec<String>,
    pub env_keys: Vec<String>,
    pub actions: Vec<SystemAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DaemonSnapshot {
    pub protocol_version: u32,
    pub daemon_version: String,
    pub team: String,
    pub channel: String,
    pub available_channels: Vec<String>,
    pub registry_url: String,
    pub kitbar_home: String,
    pub bin_dir: String,
    pub keep_daemon_on_quit: bool,
    pub offline_mode: bool,
    pub overall: OverallHealth,
    pub last_sync_at: Option<DateTime<Utc>>,
    pub sync_error: Option<String>,
    pub bootstrap: BootstrapProgress,
    pub systems: Vec<SystemStatusView>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct HelloResponse {
    pub daemon_version: String,
    pub protocol_version: u32,
    pub kitbar_home: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ReadLogsResponse {
    pub system_id: String,
    pub log_path: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSettingsParams {
    pub registry_url: Option<String>,
    pub channel: Option<String>,
    pub keep_daemon_on_quit: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub id: u64,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RpcError {
    pub code: String,
    pub message: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub id: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(tag = "event", content = "payload", rename_all = "camelCase")]
#[allow(clippy::large_enum_variant)]
pub enum DaemonEvent {
    SnapshotUpdated(DaemonSnapshot),
    BootstrapProgress(BootstrapProgress),
    LogLine {
        #[serde(rename = "systemId")]
        system_id: String,
        line: String,
    },
}

/// Generate a single standalone TypeScript file containing all IPC & UI domain types.
pub fn render_typescript_bindings() -> String {
    let header = "// AUTO-GENERATED by `cargo test -p kitbar-protocol export_typescript_bindings`\n// Do not edit manually; modify `crates/kitbar-protocol/src/` instead.\n\n";
    let decls = [
        SystemKind::decl(),
        ActionType::decl(),
        SystemAction::decl(),
        OverallHealth::decl(),
        SystemRunState::decl(),
        BootstrapProgress::decl(),
        DoctorStatus::decl(),
        DoctorCheckItem::decl(),
        DoctorReport::decl(),
        ReleaseNotesView::decl(),
        BranchSummaryView::decl(),
        ReleaseEntryView::decl(),
        SystemStatusView::decl(),
        DaemonSnapshot::decl(),
        HelloResponse::decl(),
        ReadLogsResponse::decl(),
        UpdateSettingsParams::decl(),
        RpcError::decl(),
        DaemonEvent::decl(),
    ];
    let mut out = String::from(header);
    for decl in decls {
        out.push_str("export ");
        out.push_str(&decl);
        out.push_str("\n\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn export_typescript_bindings() {
        let content = render_typescript_bindings();
        assert!(content.contains("export type DaemonSnapshot"));
        assert!(content.contains("export type SystemStatusView"));
        assert!(content.contains("export type DoctorReport"));

        let target = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/desktop/src/lib/protocol.generated.ts");
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).expect("create desktop lib dir");
        }
        std::fs::write(&target, content).expect("write protocol.generated.ts");
    }
}
