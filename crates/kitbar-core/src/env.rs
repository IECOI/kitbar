use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

#[cfg(unix)]
const PATH_START_MARKER: &str = "__KITBAR_PATH_START__";
#[cfg(unix)]
const PATH_END_MARKER: &str = "__KITBAR_PATH_END__";
#[cfg(unix)]
const MAX_PROBE_OUTPUT_BYTES: usize = 256 * 1024;
#[cfg(unix)]
const MINIMAL_UNIX_PATHS: &[&str] = &["/usr/bin", "/bin", "/usr/sbin", "/sbin"];

static PATH_CACHE: OnceLock<RwLock<Option<Vec<PathBuf>>>> = OnceLock::new();

fn cache_cell() -> &'static RwLock<Option<Vec<PathBuf>>> {
    PATH_CACHE.get_or_init(|| RwLock::new(None))
}

/// Returns the hydrated system `PATH` entries cached in memory.
///
/// Never mutates the current process environment (`std::env::set_var`).
pub fn system_path_entries() -> Vec<PathBuf> {
    if let Ok(guard) = cache_cell().read() {
        if let Some(cached) = guard.as_ref() {
            return cached.clone();
        }
    }

    let resolved = resolve_system_path_entries();
    if let Ok(mut guard) = cache_cell().write() {
        *guard = Some(resolved.clone());
    }
    resolved
}

/// Forces re-probing and refreshes the cached system `PATH` entries.
pub fn refresh_system_path_cache() {
    let resolved = resolve_system_path_entries();
    if let Ok(mut guard) = cache_cell().write() {
        *guard = Some(resolved);
    }
}

/// Prepends `extra_paths` ahead of `system_path_entries()`, preserving first-seen order without duplicates.
pub fn merge_path_entries(extra_paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for p in extra_paths {
        push_unique_path(&mut out, &mut seen, p.clone());
    }
    for p in system_path_entries() {
        push_unique_path(&mut out, &mut seen, p);
    }
    out
}

/// Resolves a bare command name (e.g. `node`, `python3`) against the child `env["PATH"]`,
/// falling back to `system_path_entries()` when `env["PATH"]` is absent or empty.
pub fn resolve_executable_in_env(command: &str, env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return None;
    }

    let dirs: Vec<PathBuf> = lookup_env_var(env, "PATH")
        .filter(|s| !s.trim().is_empty())
        .map(|raw| std::env::split_paths(raw).collect())
        .unwrap_or_else(system_path_entries);

    for dir in dirs {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Some(found) = check_executable_in_dir(&dir, trimmed, env) {
            return Some(found);
        }
    }

    None
}

#[cfg(unix)]
fn lookup_env_var<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(|s| s.as_str())
}

#[cfg(windows)]
fn lookup_env_var<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

#[cfg(unix)]
fn check_executable_in_dir(
    dir: &Path,
    command: &str,
    _env: &BTreeMap<String, String>,
) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let candidate = dir.join(command);
    let meta = std::fs::metadata(&candidate).ok()?;
    if meta.is_file() && (meta.permissions().mode() & 0o111 != 0) {
        Some(candidate)
    } else {
        None
    }
}

#[cfg(windows)]
fn check_executable_in_dir(
    dir: &Path,
    command: &str,
    env: &BTreeMap<String, String>,
) -> Option<PathBuf> {
    let candidate = dir.join(command);
    if candidate.is_file() {
        return Some(candidate);
    }
    if Path::new(command).extension().is_none() {
        let pathext = lookup_env_var(env, "PATHEXT")
            .map(|s| s.to_string())
            .or_else(|| std::env::var("PATHEXT").ok())
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_string());
        for ext in pathext.split(';') {
            let ext = ext.trim();
            if ext.is_empty() {
                continue;
            }
            let normalized = ext.to_ascii_lowercase();
            let suffix = if normalized.starts_with('.') {
                normalized
            } else {
                format!(".{normalized}")
            };
            let with_ext = dir.join(format!("{command}{suffix}"));
            if with_ext.is_file() {
                return Some(with_ext);
            }
        }
    }
    None
}

fn push_unique_path(out: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, path: PathBuf) {
    if path.as_os_str().is_empty() {
        return;
    }
    if seen.insert(path.clone()) {
        out.push(path);
    }
}

#[cfg(unix)]
fn resolve_system_path_entries() -> Vec<PathBuf> {
    let mut non_minimal = Vec::new();
    let mut minimal = Vec::new();

    if let Some(current_path) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&current_path) {
            if p.as_os_str().is_empty() {
                continue;
            }
            let is_min = MINIMAL_UNIX_PATHS.iter().any(|m| Path::new(m) == p);
            if is_min {
                minimal.push(p);
            } else {
                non_minimal.push(p);
            }
        }
    }

    let probed_paths = if std::env::var_os("KITBAR_DISABLE_SHELL_PATH_PROBE").is_some() {
        Vec::new()
    } else {
        probe_login_shell_path()
            .map(|raw| std::env::split_paths(&raw).collect())
            .unwrap_or_default()
    };

    let fallback_dirs = collect_well_known_unix_dirs();

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for p in non_minimal {
        push_unique_path(&mut out, &mut seen, p);
    }
    for p in probed_paths {
        push_unique_path(&mut out, &mut seen, p);
    }
    for p in fallback_dirs {
        push_unique_path(&mut out, &mut seen, p);
    }
    for p in minimal {
        push_unique_path(&mut out, &mut seen, p);
    }
    for m in MINIMAL_UNIX_PATHS {
        push_unique_path(&mut out, &mut seen, PathBuf::from(m));
    }
    out
}

#[cfg(windows)]
fn resolve_system_path_entries() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(current_path) = std::env::var_os("PATH") {
        for p in std::env::split_paths(&current_path) {
            push_unique_path(&mut out, &mut seen, p);
        }
    }
    out
}

#[cfg(unix)]
fn collect_well_known_unix_dirs() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    #[cfg(target_os = "macos")]
    {
        for dir in [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/usr/local/sbin",
        ] {
            candidates.push(PathBuf::from(dir));
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for dir in ["/usr/local/bin", "/usr/local/sbin"] {
            candidates.push(PathBuf::from(dir));
        }
    }

    if let Some(home) = dirs::home_dir() {
        for rel in [
            ".local/bin",
            ".cargo/bin",
            ".bun/bin",
            ".volta/bin",
            ".proto/shims",
            ".proto/bin",
            ".mise/shims",
            ".asdf/shims",
        ] {
            candidates.push(home.join(rel));
        }
    }

    candidates.into_iter().filter(|d| d.is_dir()).collect()
}

#[cfg(unix)]
fn probe_login_shell_path() -> Option<String> {
    use std::time::Duration;

    let shell = std::env::var("SHELL")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && Path::new(s).exists())
        .unwrap_or_else(|| {
            if cfg!(target_os = "macos") {
                "/bin/zsh".to_string()
            } else {
                "/bin/sh".to_string()
            }
        });

    let script = format!(
        "printf '%s%s%s' '{PATH_START_MARKER}' \"$PATH\" '{PATH_END_MARKER}'"
    );

    if let Some(path) =
        run_shell_probe(&shell, &["-l", "-i", "-c", &script], Duration::from_millis(1500))
    {
        if !path.trim().is_empty() {
            return Some(path);
        }
    }

    run_shell_probe(&shell, &["-l", "-c", &script], Duration::from_millis(800))
        .filter(|p| !p.trim().is_empty())
}

#[cfg(unix)]
fn run_shell_probe(shell: &str, args: &[&str], timeout: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let mut cmd = Command::new(shell);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);

    let mut child = cmd.spawn().ok()?;
    let pid = child.id();
    let stdout = child.stdout.take()?;

    let reader_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout
            .take(MAX_PROBE_OUTPUT_BYTES as u64)
            .read_to_end(&mut buf);
        buf
    });

    let deadline = Instant::now() + timeout;
    let exited_ok = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let pgid = -(pid as libc::pid_t);
                // SAFETY: `pgid` is the negated PID of the probe shell spawned with `process_group(0)`.
                unsafe {
                    libc::kill(pgid, libc::SIGKILL);
                }
                let _ = child.wait();
                return None;
            }
        }
    };

    if !exited_ok {
        return None;
    }

    let bytes = reader_handle.join().ok()?;
    let output = String::from_utf8_lossy(&bytes);
    extract_marked_path(&output)
}

#[cfg(unix)]
fn extract_marked_path(output: &str) -> Option<String> {
    let start_idx = output.rfind(PATH_START_MARKER)?;
    let after_start = &output[start_idx + PATH_START_MARKER.len()..];
    let end_idx = after_start.find(PATH_END_MARKER)?;
    Some(after_start[..end_idx].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[cfg(unix)]
    #[test]
    fn extract_marked_path_ignores_shell_banner_noise() {
        let noisy = "Welcome to zsh!\n__KITBAR_PATH_START__old__KITBAR_PATH_END__\n\
                     motd line\n__KITBAR_PATH_START__/opt/homebrew/bin:/usr/bin__KITBAR_PATH_END__\nbye\n";
        assert_eq!(
            extract_marked_path(noisy).as_deref(),
            Some("/opt/homebrew/bin:/usr/bin")
        );
        assert_eq!(extract_marked_path("no markers here"), None);
    }

    #[test]
    fn merge_path_entries_preserves_priority_and_dedups() {
        let sys = system_path_entries();
        let first_custom = PathBuf::from(if cfg!(windows) {
            r"C:\kitbar-test-first"
        } else {
            "/tmp/kitbar-test-first"
        });
        let dup_custom = sys.first().cloned().unwrap_or_else(|| first_custom.clone());

        let merged = merge_path_entries(&[
            first_custom.clone(),
            first_custom.clone(),
            dup_custom.clone(),
        ]);

        assert_eq!(merged.first(), Some(&first_custom));
        assert_eq!(
            merged.iter().filter(|p| *p == &first_custom).count(),
            1,
            "extra_paths entries must be deduplicated"
        );
        if let Some(first_sys) = sys.first() {
            assert_eq!(
                merged.iter().filter(|p| *p == first_sys).count(),
                1,
                "overlapping system PATH entry must appear only once"
            );
        }
    }

    #[test]
    fn resolve_executable_in_env_finds_command_in_child_path() {
        let tmp = TempDir::new().unwrap();
        let cmd_name = "kitbar-custom-tool-test";

        #[cfg(unix)]
        let expected = {
            use std::os::unix::fs::PermissionsExt;
            let bin = tmp.path().join(cmd_name);
            std::fs::write(&bin, "#!/bin/sh\necho ok\n").unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
            bin
        };

        #[cfg(windows)]
        let expected = {
            let bin = tmp.path().join(format!("{cmd_name}.cmd"));
            std::fs::write(&bin, "@echo off\r\necho ok\r\n").unwrap();
            bin
        };

        let mut env = BTreeMap::new();
        env.insert(
            "PATH".to_string(),
            tmp.path().to_string_lossy().to_string(),
        );

        let resolved =
            resolve_executable_in_env(cmd_name, &env).expect("expected command to resolve");
        assert_eq!(
            std::fs::canonicalize(&resolved).unwrap(),
            std::fs::canonicalize(&expected).unwrap()
        );
        assert!(resolve_executable_in_env("definitely-missing-kitbar-cmd", &env).is_none());
    }
}
