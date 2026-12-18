use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use kitbar_protocol::manifest::{parse_semver, SystemManifest};
use serde::{Deserialize, Serialize};

use crate::error::{KitbarError, Result};
use crate::paths::{atomic_write, KitbarPaths};
use crate::registry::extract_archive_safe;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CurrentPointer {
    version: String,
    release_dir: String,
}

/// Unpack archive into `systems/<id>/releases/<version>/` via staging dir without touching existing active release.
pub fn install_release(
    paths: &KitbarPaths,
    manifest: &SystemManifest,
    archive_path: &Path,
) -> Result<PathBuf> {
    let sys_dir = paths.system_dir(&manifest.id);
    let releases_dir = paths.releases_dir(&manifest.id);
    let data_dir = paths.data_dir(&manifest.id);
    let logs_dir = paths.logs_dir(&manifest.id);
    fs::create_dir_all(&sys_dir)?;
    fs::create_dir_all(&releases_dir)?;
    fs::create_dir_all(&data_dir)?;
    fs::create_dir_all(&logs_dir)?;

    let final_dir = paths.release_dir(&manifest.id, &manifest.version);
    if final_dir.exists() {
        return Ok(final_dir);
    }

    let staging_dir = releases_dir.join(format!(".{}.staging.{}", manifest.version, std::process::id()));
    if staging_dir.exists() {
        fs::remove_dir_all(&staging_dir)?;
    }

    if let Err(err) = extract_archive_safe(archive_path, &staging_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err);
    }

    if let Err(err) = fs::rename(&staging_dir, &final_dir) {
        let _ = fs::remove_dir_all(&staging_dir);
        return Err(err.into());
    }

    Ok(final_dir)
}

/// Atomically switch `systems/<id>/current` to `releases/<version>/`.
/// Uses symlink swap on Unix and NTFS Junction + `current.json` on Windows (no admin needed).
pub fn switch_current(paths: &KitbarPaths, system_id: &str, version: &str) -> Result<PathBuf> {
    let target = paths.release_dir(system_id, version);
    if !target.exists() {
        return Err(KitbarError::NotInstalled(format!("{system_id}@{version}")));
    }

    let link = paths.current_link(system_id);

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        let tmp_link = paths
            .system_dir(system_id)
            .join(format!(".current.tmp.{}", std::process::id()));
        let _ = fs::remove_file(&tmp_link);
        symlink(&target, &tmp_link)?;
        if let Err(err) = fs::rename(&tmp_link, &link) {
            let _ = fs::remove_file(&tmp_link);
            return Err(err.into());
        }
    }

    #[cfg(windows)]
    {
        if link.exists() || fs::symlink_metadata(&link).is_ok() {
            let _ = junction::delete(&link);
            if link.exists() {
                let _ = fs::remove_dir_all(&link);
            }
        }
        // Best-effort NTFS Directory Junction; `current.json` always acts as authoritative fallback.
        let _ = junction::create(&target, &link);
    }

    let pointer = CurrentPointer {
        version: version.to_string(),
        release_dir: target.to_string_lossy().to_string(),
    };
    let bytes = serde_json::to_vec_pretty(&pointer)
        .map_err(|e| KitbarError::Codec(e.to_string()))?;
    atomic_write(&paths.current_pointer_file(system_id), &bytes)?;

    Ok(target)
}

pub fn resolve_current_dir(paths: &KitbarPaths, system_id: &str) -> Option<PathBuf> {
    let pointer_file = paths.current_pointer_file(system_id);
    if pointer_file.exists() {
        if let Ok(raw) = fs::read_to_string(&pointer_file) {
            if let Ok(ptr) = serde_json::from_str::<CurrentPointer>(&raw) {
                let p = PathBuf::from(ptr.release_dir);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    let link = paths.current_link(system_id);
    if link.exists() {
        return fs::canonicalize(&link).ok().or(Some(link));
    }
    None
}

pub fn list_installed_versions(paths: &KitbarPaths, system_id: &str) -> Vec<String> {
    let releases = paths.releases_dir(system_id);
    let Ok(entries) = fs::read_dir(&releases) else {
        return Vec::new();
    };
    let mut versions: Vec<String> = entries
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !name.starts_with('.'))
        .collect();

    versions.sort_by(|a, b| match (parse_semver(b), parse_semver(a)) {
        (Some(vb), Some(va)) => vb.cmp(&va),
        _ => b.cmp(a),
    });
    versions
}

pub fn gc_old_releases(
    paths: &KitbarPaths,
    system_id: &str,
    active_version: &str,
    keep_count: usize,
) -> Result<()> {
    let keep = keep_count.max(1);
    let versions = list_installed_versions(paths, system_id);
    let mut kept = 0usize;
    for ver in versions {
        if ver == active_version {
            kept += 1;
            continue;
        }
        if kept < keep {
            kept += 1;
            continue;
        }
        let dir = paths.release_dir(system_id, &ver);
        if dir.exists() {
            let _ = fs::remove_dir_all(dir);
        }
    }
    Ok(())
}

/// Generate executable CLI wrapper scripts inside `bin/` injecting `shared_env` & `runtime` env.
pub fn sync_cli_shims(
    paths: &KitbarPaths,
    manifest: &SystemManifest,
    current_dir: &Path,
    injected_env: &BTreeMap<String, String>,
    extra_paths: &[PathBuf],
) -> Result<Vec<String>> {
    if manifest.shims.is_empty() {
        return Ok(Vec::new());
    }
    fs::create_dir_all(paths.bin_dir())?;
    let mut names = Vec::with_capacity(manifest.shims.len());

    for shim in &manifest.shims {
        let target_path = resolve_rel_path(current_dir, &shim.target);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let shim_path = paths.bin_dir().join(&shim.name);
            let mut script = String::from("#!/usr/bin/env sh\nset -e\n");
            for (k, v) in injected_env {
                script.push_str(&format!("export {k}={}\n", shell_quote_posix(v)));
            }
            if !extra_paths.is_empty() {
                let joined = extra_paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join(":");
                script.push_str(&format!(
                    "export PATH=\"{}:$PATH\"\n",
                    joined.replace('"', "\\\"")
                ));
            }
            let default_args = shim
                .default_args
                .iter()
                .map(|a| shell_quote_posix(a))
                .collect::<Vec<_>>()
                .join(" ");
            let target_str = shell_quote_posix(&target_path.to_string_lossy());
            if default_args.is_empty() {
                script.push_str(&format!("exec {target_str} \"$@\"\n"));
            } else {
                script.push_str(&format!("exec {target_str} {default_args} \"$@\"\n"));
            }
            atomic_write(&shim_path, script.as_bytes())?;
            fs::set_permissions(&shim_path, fs::Permissions::from_mode(0o755))?;
        }

        #[cfg(windows)]
        {
            let shim_path = paths.bin_dir().join(format!("{}.cmd", shim.name));
            let mut script = String::from("@echo off\r\nsetlocal\r\n");
            for (k, v) in injected_env {
                script.push_str(&format!("set \"{k}={v}\"\r\n"));
            }
            if !extra_paths.is_empty() {
                let joined = extra_paths
                    .iter()
                    .map(|p| p.to_string_lossy().to_string())
                    .collect::<Vec<_>>()
                    .join(";");
                script.push_str(&format!("set \"PATH={joined};%PATH%\"\r\n"));
            }
            let default_args = shim.default_args.join(" ");
            if default_args.is_empty() {
                script.push_str(&format!("\"{}\" %*\r\n", target_path.display()));
            } else {
                script.push_str(&format!(
                    "\"{}\" {default_args} %*\r\n",
                    target_path.display()
                ));
            }
            atomic_write(&shim_path, script.as_bytes())?;
        }

        names.push(shim.name.clone());
    }

    Ok(names)
}

pub fn resolve_rel_path(base: &Path, raw: &str) -> PathBuf {
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

#[cfg(unix)]
fn shell_quote_posix(raw: &str) -> String {
    format!("'{}'", raw.replace('\'', "'\"'\"'"))
}
