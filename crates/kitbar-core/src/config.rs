use std::collections::BTreeMap;
use std::fs;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{KitbarError, Result};
use crate::paths::{atomic_write, KitbarPaths};

pub const DEFAULT_REGISTRY_URL: &str = "http://127.0.0.1:19876/catalog.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct KitbarConfig {
    pub registry_url: String,
    pub channel: String,
    pub keep_daemon_on_quit: bool,
    pub max_retained_versions: usize,
    pub system_branches: BTreeMap<String, String>,
    pub dev_override: BTreeMap<String, DevOverride>,
}

impl Default for KitbarConfig {
    fn default() -> Self {
        Self {
            registry_url: DEFAULT_REGISTRY_URL.to_string(),
            channel: "stable".to_string(),
            keep_daemon_on_quit: false,
            max_retained_versions: 3,
            system_branches: BTreeMap::new(),
            dev_override: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevOverride {
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub work_dir: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub ports: Vec<u16>,
}

const fn default_true() -> bool {
    true
}

impl KitbarConfig {
    pub fn load_or_create(paths: &KitbarPaths) -> Result<Self> {
        let file = paths.config_file();
        if !file.exists() {
            let cfg = Self::default();
            cfg.save(paths)?;
            return Ok(cfg);
        }
        let raw = fs::read_to_string(&file)?;
        toml::from_str::<Self>(&raw)
            .map_err(|e| KitbarError::Codec(format!("解析 config.toml 失败: {e}")))
    }

    pub fn save(&self, paths: &KitbarPaths) -> Result<()> {
        let serialized = toml::to_string_pretty(self)
            .map_err(|e| KitbarError::Codec(format!("序列化 config.toml 失败: {e}")))?;
        atomic_write(&paths.config_file(), serialized.as_bytes())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct KitbarState {
    pub last_sync_at: Option<DateTime<Utc>>,
    pub last_catalog_team: Option<String>,
    pub installed: BTreeMap<String, InstalledSystemRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledSystemRecord {
    pub id: String,
    pub active_version: String,
    #[serde(default)]
    pub active_branch: Option<String>,
    #[serde(default)]
    pub previous_version: Option<String>,
    #[serde(default)]
    pub completed_once_hooks: Vec<String>,
    #[serde(default = "default_true")]
    pub desired_running: bool,
    pub updated_at: DateTime<Utc>,
}

impl KitbarState {
    pub fn load_or_default(paths: &KitbarPaths) -> Result<Self> {
        let file = paths.state_file();
        if !file.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&file)?;
        serde_json::from_str::<Self>(&raw)
            .map_err(|e| KitbarError::Codec(format!("解析 state.json 失败: {e}")))
    }

    pub fn save(&self, paths: &KitbarPaths) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(self)
            .map_err(|e| KitbarError::Codec(format!("序列化 state.json 失败: {e}")))?;
        atomic_write(&paths.state_file(), &bytes)
    }
}
