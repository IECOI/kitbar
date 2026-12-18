use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use semver::Version;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use ts_rs::TS;

#[derive(Debug, Error)]
pub enum ManifestValidationError {
    #[error("无效的 schema_version: {0}（当前支持 \"1\"）")]
    UnsupportedSchema(String),
    #[error("系统 ID 不能为空")]
    EmptyId,
    #[error("系统 {0} 版本号 \"{1}\" 不是合法的 SemVer")]
    InvalidSemver(String, String),
    #[error("系统 {0} 的 artifacts 不能为空")]
    EmptyArtifacts(String),
    #[error("系统 {0} 为 daemon 类型，但未声明 service 配置")]
    MissingServiceSpec(String),
    #[error("系统 {0} 的 service.command 不能为空")]
    EmptyServiceCommand(String),
    #[error("系统 {0} 为 cli 类型，但未声明任何 shims")]
    MissingCliShims(String),
    #[error("系统 {0} 的 branches 包含空分支名称")]
    EmptyBranchName(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReleaseNotes {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub breaking_changes: Vec<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogBranchSpec {
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    pub latest_version: String,
    #[serde(default)]
    pub min_supported_version: Option<String>,
    pub manifest_url: String,
    #[serde(default)]
    pub stability: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogReleaseItem {
    pub version: String,
    #[serde(default = "default_branch_stable")]
    pub branch: String,
    pub manifest_url: String,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub release_notes: Option<ReleaseNotes>,
    #[serde(default)]
    pub yanked: bool,
}

fn default_branch_stable() -> String {
    "stable".to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SystemKind {
    Runtime,
    Daemon,
    Cli,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TeamCatalog {
    pub schema_version: String,
    pub team: String,
    pub channel: String,
    #[serde(default)]
    pub available_channels: Vec<String>,
    #[serde(default)]
    pub updated_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub shared_env: BTreeMap<String, String>,
    #[serde(default)]
    pub systems: Vec<CatalogSystemEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogSystemEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub kind: SystemKind,
    pub latest_version: String,
    #[serde(default)]
    pub min_supported_version: Option<String>,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub manifest_url: String,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub branches: BTreeMap<String, CatalogBranchSpec>,
    #[serde(default)]
    pub releases: Vec<CatalogReleaseItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemManifest {
    pub schema_version: String,
    pub id: String,
    pub version: String,
    pub kind: SystemKind,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub release_notes: Option<ReleaseNotes>,
    #[serde(default)]
    pub artifacts: BTreeMap<String, ArtifactSpec>,
    #[serde(default)]
    pub requires: Vec<SystemRequirement>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub env_exports: BTreeMap<String, String>,
    #[serde(default)]
    pub path_exports: Vec<String>,
    #[serde(default)]
    pub bootstrap: Vec<BootstrapHook>,
    #[serde(default)]
    pub service: Option<ServiceSpec>,
    #[serde(default)]
    pub shims: Vec<ShimSpec>,
    #[serde(default)]
    pub actions: Vec<SystemAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtifactSpec {
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub ed25519_sig: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemRequirement {
    pub system_id: String,
    #[serde(default)]
    pub min_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootstrapHook {
    pub id: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub run_once_per_version: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceSpec {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub ports: Vec<u16>,
    #[serde(default = "default_graceful_shutdown_ms")]
    pub graceful_shutdown_ms: u64,
    #[serde(default)]
    pub restart_policy: RestartPolicy,
    #[serde(default)]
    pub healthcheck: Option<HealthCheckSpec>,
}

const fn default_graceful_shutdown_ms() -> u64 {
    5_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestartPolicy {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_max_retries")]
    pub max_retries: u32,
    #[serde(default = "default_initial_backoff_ms")]
    pub initial_backoff_ms: u64,
    #[serde(default = "default_max_backoff_ms")]
    pub max_backoff_ms: u64,
}

impl Default for RestartPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            max_retries: default_max_retries(),
            initial_backoff_ms: default_initial_backoff_ms(),
            max_backoff_ms: default_max_backoff_ms(),
        }
    }
}

const fn default_true() -> bool {
    true
}

const fn default_max_retries() -> u32 {
    5
}

const fn default_initial_backoff_ms() -> u64 {
    1_000
}

const fn default_max_backoff_ms() -> u64 {
    15_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HealthCheckSpec {
    Http {
        url: String,
        #[serde(default = "default_hc_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_hc_timeout_ms")]
        timeout_ms: u64,
        #[serde(default = "default_failure_threshold")]
        failure_threshold: u32,
    },
    Tcp {
        #[serde(default = "default_loopback_host")]
        host: String,
        port: u16,
        #[serde(default = "default_hc_interval_ms")]
        interval_ms: u64,
        #[serde(default = "default_hc_timeout_ms")]
        timeout_ms: u64,
        #[serde(default = "default_failure_threshold")]
        failure_threshold: u32,
    },
}

const fn default_hc_interval_ms() -> u64 {
    5_000
}

const fn default_hc_timeout_ms() -> u64 {
    2_000
}

const fn default_failure_threshold() -> u32 {
    3
}

fn default_loopback_host() -> String {
    "127.0.0.1".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShimSpec {
    pub name: String,
    pub target: String,
    #[serde(default)]
    pub default_args: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ActionType {
    OpenUrl,
    CopyText,
}

impl<'de> Deserialize<'de> for ActionType {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        match raw.as_str() {
            "openUrl" | "open_url" => Ok(Self::OpenUrl),
            "copyText" | "copy_text" => Ok(Self::CopyText),
            other => Err(serde::de::Error::unknown_variant(
                other,
                &["openUrl", "open_url", "copyText", "copy_text"],
            )),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SystemAction {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub action_type: ActionType,
    pub target: String,
}

impl TeamCatalog {
    pub fn validate(&self) -> Result<(), ManifestValidationError> {
        if self.schema_version != "1" {
            return Err(ManifestValidationError::UnsupportedSchema(
                self.schema_version.clone(),
            ));
        }
        for entry in &self.systems {
            if entry.id.trim().is_empty() {
                return Err(ManifestValidationError::EmptyId);
            }
            if !is_safe_version_string(&entry.latest_version) {
                return Err(ManifestValidationError::InvalidSemver(
                    entry.id.clone(),
                    entry.latest_version.clone(),
                ));
            }
            if let Some(min_v) = &entry.min_supported_version {
                if !is_safe_version_string(min_v) {
                    return Err(ManifestValidationError::InvalidSemver(
                        entry.id.clone(),
                        min_v.clone(),
                    ));
                }
            }
            for (branch_name, branch_spec) in &entry.branches {
                if branch_name.trim().is_empty() {
                    return Err(ManifestValidationError::EmptyBranchName(entry.id.clone()));
                }
                if !is_safe_version_string(&branch_spec.latest_version) {
                    return Err(ManifestValidationError::InvalidSemver(
                        entry.id.clone(),
                        branch_spec.latest_version.clone(),
                    ));
                }
                if let Some(min_v) = &branch_spec.min_supported_version {
                    if !is_safe_version_string(min_v) {
                        return Err(ManifestValidationError::InvalidSemver(
                            entry.id.clone(),
                            min_v.clone(),
                        ));
                    }
                }
            }
            for rel in &entry.releases {
                if !is_safe_version_string(&rel.version) {
                    return Err(ManifestValidationError::InvalidSemver(
                        entry.id.clone(),
                        rel.version.clone(),
                    ));
                }
            }
        }
        Ok(())
    }
}

impl CatalogSystemEntry {
    /// Return normalized branch specs, synthesizing the catalog default branch when `branches` is empty.
    pub fn resolved_branches(&self, catalog_channel: &str) -> BTreeMap<String, CatalogBranchSpec> {
        if !self.branches.is_empty() {
            return self.branches.clone();
        }
        let fallback_name = self
            .default_branch
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if catalog_channel.trim().is_empty() {
                    "stable"
                } else {
                    catalog_channel.trim()
                }
            })
            .to_string();
        BTreeMap::from([(
            fallback_name,
            CatalogBranchSpec {
                label: None,
                description: None,
                latest_version: self.latest_version.clone(),
                min_supported_version: self.min_supported_version.clone(),
                manifest_url: self.manifest_url.clone(),
                stability: None,
            },
        )])
    }

    pub fn default_branch_name(&self, catalog_channel: &str) -> String {
        let branches = self.resolved_branches(catalog_channel);
        if let Some(def) = &self.default_branch {
            if branches.contains_key(def) {
                return def.clone();
            }
        }
        if branches.contains_key(catalog_channel) {
            return catalog_channel.to_string();
        }
        if branches.contains_key("stable") {
            return "stable".to_string();
        }
        branches
            .keys()
            .next()
            .cloned()
            .unwrap_or_else(|| "stable".to_string())
    }

    /// Resolve effective `(branch_name, spec, is_overridden)` following override -> global_channel -> default.
    pub fn resolve_branch(
        &self,
        catalog_channel: &str,
        global_channel: &str,
        system_override: Option<&str>,
    ) -> (String, CatalogBranchSpec, bool) {
        let branches = self.resolved_branches(catalog_channel);
        if let Some(ovr) = system_override.filter(|s| !s.trim().is_empty()) {
            if let Some(spec) = branches.get(ovr) {
                return (ovr.to_string(), spec.clone(), true);
            }
        }
        if !global_channel.trim().is_empty() {
            if let Some(spec) = branches.get(global_channel) {
                return (global_channel.to_string(), spec.clone(), false);
            }
        }
        let default_name = self.default_branch_name(catalog_channel);
        let spec = branches.get(&default_name).cloned().unwrap_or_else(|| CatalogBranchSpec {
            label: None,
            description: None,
            latest_version: self.latest_version.clone(),
            min_supported_version: self.min_supported_version.clone(),
            manifest_url: self.manifest_url.clone(),
            stability: None,
        });
        (default_name, spec, false)
    }

    pub fn find_release(&self, version: &str) -> Option<&CatalogReleaseItem> {
        self.releases.iter().find(|r| r.version == version)
    }

    pub fn find_manifest_url(&self, version: &str, catalog_channel: &str) -> Option<String> {
        if let Some(rel) = self.find_release(version) {
            return Some(rel.manifest_url.clone());
        }
        let branches = self.resolved_branches(catalog_channel);
        for spec in branches.values() {
            if spec.latest_version == version {
                return Some(spec.manifest_url.clone());
            }
        }
        if self.latest_version == version {
            return Some(self.manifest_url.clone());
        }
        None
    }
}

impl SystemManifest {
    pub fn validate(&self) -> Result<(), ManifestValidationError> {
        if self.schema_version != "1" {
            return Err(ManifestValidationError::UnsupportedSchema(
                self.schema_version.clone(),
            ));
        }
        if self.id.trim().is_empty() {
            return Err(ManifestValidationError::EmptyId);
        }
        if !is_safe_version_string(&self.version) {
            return Err(ManifestValidationError::InvalidSemver(
                self.id.clone(),
                self.version.clone(),
            ));
        }
        if self.artifacts.is_empty() {
            return Err(ManifestValidationError::EmptyArtifacts(self.id.clone()));
        }
        match self.kind {
            SystemKind::Daemon => {
                let svc = self
                    .service
                    .as_ref()
                    .ok_or_else(|| ManifestValidationError::MissingServiceSpec(self.id.clone()))?;
                if svc.command.trim().is_empty() {
                    return Err(ManifestValidationError::EmptyServiceCommand(
                        self.id.clone(),
                    ));
                }
            }
            SystemKind::Cli => {
                if self.shims.is_empty() {
                    return Err(ManifestValidationError::MissingCliShims(self.id.clone()));
                }
            }
            SystemKind::Runtime => {}
        }
        Ok(())
    }
}

pub fn is_safe_version_string(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..") {
        return false;
    }
    parse_semver(trimmed).is_some()
}

pub fn parse_semver(raw: &str) -> Option<Version> {
    let trimmed = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    Version::parse(trimmed).ok()
}

pub fn is_update_available(installed: Option<&str>, latest: &str) -> bool {
    let Some(installed_raw) = installed else {
        return false;
    };
    match (parse_semver(installed_raw), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => installed_raw != latest,
    }
}

pub fn is_below_min_version(installed: Option<&str>, min_supported: Option<&str>) -> bool {
    let (Some(installed_raw), Some(min_raw)) = (installed, min_supported) else {
        return false;
    };
    match (parse_semver(installed_raw), parse_semver(min_raw)) {
        (Some(cur), Some(min_v)) => cur < min_v,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert!(is_update_available(Some("1.0.0"), "1.1.0"));
        assert!(is_update_available(Some("v1.0.0"), "1.0.1"));
        assert!(!is_update_available(Some("1.1.0"), "1.1.0"));
        assert!(!is_update_available(None, "1.1.0"));
        assert!(is_below_min_version(Some("1.2.9"), Some("1.3.0")));
        assert!(!is_below_min_version(Some("1.3.0"), Some("1.3.0")));
    }

    #[test]
    fn validates_daemon_manifest_and_rejects_missing_service() {
        let mut manifest = SystemManifest {
            schema_version: "1".into(),
            id: "demo-gateway".into(),
            version: "1.0.0".into(),
            kind: SystemKind::Daemon,
            branch: None,
            published_at: None,
            release_notes: None,
            artifacts: BTreeMap::from([(
                "darwin-arm64".into(),
                ArtifactSpec {
                    url: "http://127.0.0.1:19876/a.tar.gz".into(),
                    sha256: "abc".into(),
                    ed25519_sig: None,
                },
            )]),
            requires: vec![],
            env: BTreeMap::new(),
            env_exports: BTreeMap::new(),
            path_exports: vec![],
            bootstrap: vec![],
            service: None,
            shims: vec![],
            actions: vec![],
        };
        assert!(matches!(
            manifest.validate(),
            Err(ManifestValidationError::MissingServiceSpec(_))
        ));

        manifest.service = Some(ServiceSpec {
            command: "./bin/gateway".into(),
            args: vec![],
            ports: vec![18080],
            graceful_shutdown_ms: 5000,
            restart_policy: RestartPolicy::default(),
            healthcheck: None,
        });
        assert!(manifest.validate().is_ok());
    }

    #[test]
    fn catalog_backward_compatible_and_resolves_branches_and_release_notes() {
        let legacy_json = r#"{
            "schema_version": "1",
            "team": "IM",
            "channel": "stable",
            "systems": [{
                "id": "svc",
                "name": "Service",
                "kind": "daemon",
                "latest_version": "1.0.0",
                "manifest_url": "http://127.0.0.1:19876/systems/svc/1.0.0/manifest.json"
            }]
        }"#;
        let legacy: TeamCatalog = serde_json::from_str(legacy_json).expect("parse legacy catalog");
        assert!(legacy.validate().is_ok());
        let (branch, spec, overridden) =
            legacy.systems[0].resolve_branch(&legacy.channel, "stable", None);
        assert_eq!(branch, "stable");
        assert_eq!(spec.latest_version, "1.0.0");
        assert!(!overridden);

        let multi_json = r#"{
            "schema_version": "1",
            "team": "IM",
            "channel": "stable",
            "available_channels": ["stable", "beta"],
            "systems": [{
                "id": "svc",
                "name": "Service",
                "kind": "daemon",
                "latest_version": "1.1.0",
                "default_branch": "stable",
                "manifest_url": "http://127.0.0.1:19876/systems/svc/1.1.0/manifest.json",
                "branches": {
                    "stable": {
                        "latest_version": "1.1.0",
                        "manifest_url": "http://127.0.0.1:19876/systems/svc/1.1.0/manifest.json"
                    },
                    "beta": {
                        "label": "体验版",
                        "latest_version": "1.2.0-beta.1",
                        "manifest_url": "http://127.0.0.1:19876/systems/svc/1.2.0-beta.1/manifest.json",
                        "stability": "beta"
                    }
                },
                "releases": [{
                    "version": "1.2.0-beta.1",
                    "branch": "beta",
                    "manifest_url": "http://127.0.0.1:19876/systems/svc/1.2.0-beta.1/manifest.json",
                    "release_notes": {
                        "summary": "新增特性",
                        "highlights": ["更快路由"],
                        "breaking_changes": ["需要更新配置"]
                    }
                }]
            }]
        }"#;
        let multi: TeamCatalog = serde_json::from_str(multi_json).expect("parse multi branch catalog");
        assert!(multi.validate().is_ok());
        let entry = &multi.systems[0];
        let (b1, s1, o1) = entry.resolve_branch("stable", "beta", None);
        assert_eq!(b1, "beta");
        assert_eq!(s1.latest_version, "1.2.0-beta.1");
        assert!(!o1);

        let (b2, s2, o2) = entry.resolve_branch("stable", "beta", Some("stable"));
        assert_eq!(b2, "stable");
        assert_eq!(s2.latest_version, "1.1.0");
        assert!(o2);

        let rel = entry.find_release("1.2.0-beta.1").expect("release found");
        assert_eq!(
            rel.release_notes.as_ref().unwrap().breaking_changes,
            vec!["需要更新配置".to_string()]
        );
    }

    #[test]
    fn rejects_unsafe_or_invalid_branch_versions() {
        let bad_json = r#"{
            "schema_version": "1",
            "team": "IM",
            "channel": "stable",
            "systems": [{
                "id": "svc",
                "name": "Service",
                "kind": "daemon",
                "latest_version": "1.0.0",
                "manifest_url": "http://127.0.0.1/m.json",
                "branches": {
                    "beta": {
                        "latest_version": "not-semver",
                        "manifest_url": "http://127.0.0.1/b.json"
                    }
                }
            }]
        }"#;
        let cat: TeamCatalog = serde_json::from_str(bad_json).unwrap();
        assert!(matches!(
            cat.validate(),
            Err(ManifestValidationError::InvalidSemver(_, _))
        ));
    }

    #[test]
    fn action_type_accepts_snake_and_camel_case_and_serializes_camel_case() {
        assert_eq!(
            serde_json::from_str::<ActionType>("\"open_url\"").unwrap(),
            ActionType::OpenUrl
        );
        assert_eq!(
            serde_json::from_str::<ActionType>("\"openUrl\"").unwrap(),
            ActionType::OpenUrl
        );
        assert_eq!(
            serde_json::from_str::<ActionType>("\"copy_text\"").unwrap(),
            ActionType::CopyText
        );
        assert_eq!(
            serde_json::from_str::<ActionType>("\"copyText\"").unwrap(),
            ActionType::CopyText
        );
        assert_eq!(
            serde_json::to_string(&ActionType::OpenUrl).unwrap(),
            "\"openUrl\""
        );
        assert_eq!(
            serde_json::to_string(&ActionType::CopyText).unwrap(),
            "\"copyText\""
        );
    }
}
