use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use sha2::{Digest, Sha256};

use crate::error::{KitbarError, Result};

#[derive(Debug, Clone)]
pub struct KitbarPaths {
    pub root: PathBuf,
    #[allow(dead_code)]
    is_custom_home: bool,
}

impl KitbarPaths {
    pub fn resolve() -> Result<Self> {
        if let Ok(custom) = std::env::var("KITBAR_HOME") {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                return Ok(Self {
                    root: PathBuf::from(trimmed),
                    is_custom_home: true,
                });
            }
        }
        Self::resolve_default()
    }

    pub fn from_root(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            is_custom_home: true,
        }
    }

    #[cfg(unix)]
    fn resolve_default() -> Result<Self> {
        let home = dirs::home_dir().ok_or(KitbarError::HomeDirUnavailable)?;
        Ok(Self {
            root: home.join(".kitbar"),
            is_custom_home: false,
        })
    }

    #[cfg(windows)]
    fn resolve_default() -> Result<Self> {
        let local_data = dirs::data_local_dir().ok_or(KitbarError::HomeDirUnavailable)?;
        Ok(Self {
            root: local_data.join("Kitbar"),
            is_custom_home: false,
        })
    }

    pub fn ensure_base_dirs(&self) -> Result<()> {
        for dir in [
            &self.root,
            &self.run_dir(),
            &self.bin_dir(),
            &self.runtimes_dir(),
            &self.systems_dir(),
            &self.daemon_logs_dir(),
            &self.registry_cache_dir(),
            &self.downloads_cache_dir(),
        ] {
            fs::create_dir_all(dir)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(self.run_dir(), fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }

    pub fn config_file(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn state_file(&self) -> PathBuf {
        self.root.join("state.json")
    }

    pub fn run_dir(&self) -> PathBuf {
        self.root.join("run")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.run_dir().join("kitbard.lock")
    }

    #[cfg(unix)]
    pub fn ipc_endpoint(&self) -> String {
        self.run_dir()
            .join("kitbard.sock")
            .to_string_lossy()
            .to_string()
    }

    #[cfg(windows)]
    pub fn ipc_endpoint(&self) -> String {
        if !self.is_custom_home {
            return r"\\.\pipe\kitbard".to_string();
        }
        let mut hasher = Sha256::new();
        hasher.update(self.root.to_string_lossy().as_bytes());
        let digest = hex::encode(hasher.finalize());
        format!(r"\\.\pipe\kitbard-{}", &digest[..12])
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.root.join("bin")
    }

    pub fn runtimes_dir(&self) -> PathBuf {
        self.root.join("runtimes")
    }

    pub fn systems_dir(&self) -> PathBuf {
        self.root.join("systems")
    }

    pub fn system_dir(&self, id: &str) -> PathBuf {
        self.systems_dir().join(id)
    }

    pub fn releases_dir(&self, id: &str) -> PathBuf {
        self.system_dir(id).join("releases")
    }

    pub fn release_dir(&self, id: &str, version: &str) -> PathBuf {
        self.releases_dir(id).join(version)
    }

    pub fn current_link(&self, id: &str) -> PathBuf {
        self.system_dir(id).join("current")
    }

    pub fn current_pointer_file(&self, id: &str) -> PathBuf {
        self.system_dir(id).join("current.json")
    }

    pub fn data_dir(&self, id: &str) -> PathBuf {
        self.system_dir(id).join("data")
    }

    pub fn logs_dir(&self, id: &str) -> PathBuf {
        self.system_dir(id).join("logs")
    }

    pub fn service_log_file(&self, id: &str) -> PathBuf {
        self.logs_dir(id).join("service.log")
    }

    pub fn daemon_logs_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn registry_cache_dir(&self) -> PathBuf {
        self.root.join("cache").join("registry")
    }

    pub fn downloads_cache_dir(&self) -> PathBuf {
        self.root.join("cache").join("downloads")
    }

    pub fn cached_catalog_file(&self) -> PathBuf {
        self.registry_cache_dir().join("catalog.json")
    }

    pub fn cached_manifest_file(&self, id: &str, version: &str) -> PathBuf {
        self.registry_cache_dir()
            .join(format!("{id}-{version}.manifest.json"))
    }
}

/// Write bytes atomically via sibling `.tmp` -> `sync_all` -> `rename`.
pub fn atomic_write(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp_path = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}
