use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use flate2::read::GzDecoder;
use futures_util::StreamExt;
use kitbar_protocol::manifest::{ArtifactSpec, SystemManifest, TeamCatalog};
use sha2::{Digest, Sha256};
use tar::Archive;
use tokio::io::AsyncWriteExt;
use tracing::{info, warn};
use zip::ZipArchive;

use crate::error::{KitbarError, Result};
use crate::paths::{atomic_write, KitbarPaths};

#[derive(Debug, Clone)]
pub struct RegistryClient {
    http: reqwest::Client,
}

impl RegistryClient {
    pub fn new() -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(4))
            .timeout(Duration::from_secs(30))
            .user_agent(concat!("kitbar/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| KitbarError::RegistryRequest(e.to_string()))?;
        Ok(Self { http })
    }

    pub async fn fetch_catalog(
        &self,
        url: &str,
        paths: &KitbarPaths,
    ) -> Result<(TeamCatalog, bool, Option<String>)> {
        match self.fetch_json::<TeamCatalog>(url).await {
            Ok(catalog) => {
                catalog.validate()?;
                let raw = serde_json::to_vec_pretty(&catalog)
                    .map_err(|e| KitbarError::Codec(e.to_string()))?;
                atomic_write(&paths.cached_catalog_file(), &raw)?;
                Ok((catalog, false, None))
            }
            Err(remote_err) => {
                let cache_path = paths.cached_catalog_file();
                if cache_path.exists() {
                    warn!(error = %remote_err, "Registry 不可达，回退使用本地缓存 catalog.json");
                    let raw = fs::read_to_string(&cache_path)?;
                    let catalog: TeamCatalog = serde_json::from_str(&raw)
                        .map_err(|e| KitbarError::Codec(format!("缓存 catalog.json 损坏: {e}")))?;
                    catalog.validate()?;
                    return Ok((catalog, true, Some(remote_err.to_string())));
                }
                Err(remote_err)
            }
        }
    }

    pub async fn fetch_manifest(
        &self,
        id: &str,
        version: &str,
        url: &str,
        paths: &KitbarPaths,
    ) -> Result<SystemManifest> {
        let cache_path = paths.cached_manifest_file(id, version);
        match self.fetch_json::<SystemManifest>(url).await {
            Ok(manifest) => {
                manifest.validate()?;
                let raw = serde_json::to_vec_pretty(&manifest)
                    .map_err(|e| KitbarError::Codec(e.to_string()))?;
                atomic_write(&cache_path, &raw)?;
                Ok(manifest)
            }
            Err(remote_err) => {
                if cache_path.exists() {
                    warn!(id, version, error = %remote_err, "回退读取本地缓存 manifest.json");
                    let raw = fs::read_to_string(&cache_path)?;
                    let manifest: SystemManifest = serde_json::from_str(&raw)
                        .map_err(|e| KitbarError::Codec(format!("缓存 manifest.json 损坏: {e}")))?;
                    manifest.validate()?;
                    return Ok(manifest);
                }
                Err(remote_err)
            }
        }
    }

    pub fn load_cached_manifest(
        &self,
        id: &str,
        version: &str,
        paths: &KitbarPaths,
    ) -> Result<Option<SystemManifest>> {
        let cache_path = paths.cached_manifest_file(id, version);
        if !cache_path.exists() {
            return Ok(None);
        }
        let raw = fs::read_to_string(&cache_path)?;
        let manifest: SystemManifest = serde_json::from_str(&raw)
            .map_err(|e| KitbarError::Codec(format!("缓存 manifest.json 损坏: {e}")))?;
        Ok(Some(manifest))
    }

    async fn fetch_json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T> {
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|e| KitbarError::RegistryRequest(format!("{url}: {e}")))?;
        if !resp.status().is_success() {
            return Err(KitbarError::RegistryRequest(format!(
                "{url} 返回状态码 {}",
                resp.status()
            )));
        }
        resp.json::<T>()
            .await
            .map_err(|e| KitbarError::RegistryRequest(format!("{url} JSON 解析失败: {e}")))
    }

    pub async fn download_and_verify(
        &self,
        artifact: &ArtifactSpec,
        dest_path: &Path,
    ) -> Result<()> {
        if let Some(parent) = dest_path.parent() {
            fs::create_dir_all(parent)?;
        }

        // Reuse existing cached archive if its SHA256 already matches.
        if dest_path.exists() {
            if let Ok(existing_hash) = compute_file_sha256(dest_path) {
                if existing_hash.eq_ignore_ascii_case(&artifact.sha256) {
                    info!(path = %dest_path.display(), "命中本地已校验归档缓存");
                    return Ok(());
                }
            }
            let _ = fs::remove_file(dest_path);
        }

        let part_path = dest_path.with_extension("part");
        let _ = fs::remove_file(&part_path);

        let resp = self
            .http
            .get(&artifact.url)
            .send()
            .await
            .map_err(|e| KitbarError::RegistryRequest(format!("{}: {e}", artifact.url)))?;
        if !resp.status().is_success() {
            return Err(KitbarError::RegistryRequest(format!(
                "{} 返回状态码 {}",
                artifact.url,
                resp.status()
            )));
        }

        let mut file = tokio::fs::File::create(&part_path).await?;
        let mut hasher = Sha256::new();
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res
                .map_err(|e| KitbarError::RegistryRequest(format!("下载中断: {e}")))?;
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        file.sync_all().await?;
        drop(file);

        let actual = hex::encode(hasher.finalize());
        let expected = artifact.sha256.trim().to_ascii_lowercase();
        if actual != expected {
            let _ = fs::remove_file(&part_path);
            return Err(KitbarError::ChecksumMismatch {
                path: dest_path.display().to_string(),
                expected,
                actual,
            });
        }

        fs::rename(&part_path, dest_path)?;
        Ok(())
    }
}

pub fn current_platform_key() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "darwin-arm64",
        ("macos", "x86_64") => "darwin-x64",
        ("windows", "x86_64") => "windows-x64",
        ("windows", "aarch64") => "windows-arm64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        _ => "unknown",
    }
}

pub fn select_artifact(manifest: &SystemManifest) -> Result<&ArtifactSpec> {
    let plat = current_platform_key();
    manifest
        .artifacts
        .get(plat)
        .or_else(|| manifest.artifacts.get("universal"))
        .or_else(|| manifest.artifacts.get("any"))
        .ok_or_else(|| KitbarError::UnsupportedPlatform(manifest.id.clone(), plat.to_string()))
}

pub fn compute_file_sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 65_536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// Safely extract `.tar.gz`/`.tgz` or `.zip` into `dest_dir`, blocking Zip Slip path traversal.
pub fn extract_archive_safe(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    fs::create_dir_all(dest_dir)?;
    let lower = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        extract_tar_gz_safe(archive_path, dest_dir)
    } else if lower.ends_with(".zip") {
        extract_zip_safe(archive_path, dest_dir)
    } else {
        Err(KitbarError::ArchiveExtract(format!(
            "不支持的归档格式: {}",
            archive_path.display()
        )))
    }
}

fn validate_relative_path(raw: &Path) -> Result<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in raw.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(KitbarError::UnsafeArchivePath(
                    raw.to_string_lossy().to_string(),
                ));
            }
        }
    }
    Ok(clean)
}

fn extract_tar_gz_safe(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(archive_path)?;
    let decoder = GzDecoder::new(file);
    let mut archive = Archive::new(decoder);

    let entries = archive
        .entries()
        .map_err(|e| KitbarError::ArchiveExtract(e.to_string()))?;

    for entry_res in entries {
        let mut entry = entry_res.map_err(|e| KitbarError::ArchiveExtract(e.to_string()))?;
        let entry_path = entry
            .path()
            .map_err(|e| KitbarError::ArchiveExtract(e.to_string()))?
            .into_owned();
        let rel = validate_relative_path(&entry_path)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        let target = dest_dir.join(&rel);
        let entry_type = entry.header().entry_type();

        if entry_type.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            return Err(KitbarError::UnsafeArchivePath(format!(
                "不允许归档中包含符号链接/硬链接: {}",
                rel.display()
            )));
        }
        if entry_type.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&target)?;
            io::copy(&mut entry, &mut out)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(mode) = entry.header().mode() {
                    let safe_mode = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
                    let _ = fs::set_permissions(&target, fs::Permissions::from_mode(safe_mode));
                }
            }
        }
    }
    Ok(())
}

fn extract_zip_safe(archive_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(archive_path)?;
    let mut archive =
        ZipArchive::new(file).map_err(|e| KitbarError::ArchiveExtract(e.to_string()))?;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| KitbarError::ArchiveExtract(e.to_string()))?;
        let entry_name = entry
            .name()
            .map_err(|e| KitbarError::ArchiveExtract(e.to_string()))?;
        let raw_path = PathBuf::from(entry_name.as_ref());
        let rel = validate_relative_path(&raw_path)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        if entry.is_symlink() {
            return Err(KitbarError::UnsafeArchivePath(format!(
                "不允许归档中包含符号链接: {}",
                rel.display()
            )));
        }
        let target = dest_dir.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out = File::create(&target)?;
        io::copy(&mut entry, &mut out)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                let safe_mode = if mode & 0o111 != 0 { 0o755 } else { 0o644 };
                let _ = fs::set_permissions(&target, fs::Permissions::from_mode(safe_mode));
            }
        }
    }
    Ok(())
}
