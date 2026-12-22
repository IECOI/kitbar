use std::collections::HashSet;
use std::fs;
use std::net::TcpListener;

use chrono::Utc;
use kitbar_protocol::ipc::{DoctorCheckItem, DoctorReport, DoctorStatus};
use kitbar_protocol::manifest::{SystemKind, TeamCatalog};

use crate::error::Result;
#[cfg(unix)]
use crate::paths::atomic_write;
use crate::paths::KitbarPaths;
use crate::supervisor::RuntimeTelemetry;

pub fn run_doctor(
    paths: &KitbarPaths,
    registry_url: &str,
    offline_mode: bool,
    sync_error: Option<&str>,
    catalog: Option<&TeamCatalog>,
    telemetry: &std::collections::HashMap<String, RuntimeTelemetry>,
    system_ports: &[(String, Vec<u16>)],
) -> DoctorReport {
    let mut checks = Vec::new();

    // 1. IPC / Daemon lock check
    checks.push(DoctorCheckItem {
        id: "daemon_ipc".into(),
        title: "后台守护进程 kitbard".into(),
        status: DoctorStatus::Ok,
        detail: format!("已连接本地 IPC（{}）", paths.ipc_endpoint()),
        fixable: false,
    });

    // 2. Registry sync / offline cache check
    if offline_mode || sync_error.is_some() {
        checks.push(DoctorCheckItem {
            id: "registry".into(),
            title: "团队 HTTP Registry 同步".into(),
            status: DoctorStatus::Warning,
            detail: format!(
                "当前使用离线缓存（{}），远端不可达: {}",
                registry_url,
                sync_error.unwrap_or("网络异常")
            ),
            fixable: true,
        });
    } else {
        checks.push(DoctorCheckItem {
            id: "registry".into(),
            title: "团队 HTTP Registry 同步".into(),
            status: DoctorStatus::Ok,
            detail: format!("已同步远端清单（免 Git 权限 · {registry_url}）"),
            fixable: false,
        });
    }

    // 3. ~/.kitbar/bin in PATH check
    let bin_dir = paths.bin_dir();
    let in_path = is_dir_in_path(&bin_dir);
    checks.push(if in_path {
        DoctorCheckItem {
            id: "path_shim".into(),
            title: "CLI PATH 入口注入".into(),
            status: DoctorStatus::Ok,
            detail: format!("{} 已包含在环境变量 PATH 中", bin_dir.display()),
            fixable: false,
        }
    } else {
        DoctorCheckItem {
            id: "path_shim".into(),
            title: "CLI PATH 入口注入".into(),
            status: DoctorStatus::Warning,
            detail: format!(
                "{} 尚未加入 Shell PATH，终端可能无法直接调用团队 CLI",
                bin_dir.display()
            ),
            fixable: true,
        }
    });

    // 4. Runtime base check
    if let Some(cat) = catalog {
        let runtime_entries: Vec<_> = cat
            .systems
            .iter()
            .filter(|s| s.kind == SystemKind::Runtime)
            .collect();
        if !runtime_entries.is_empty() {
            let missing: Vec<&str> = runtime_entries
                .iter()
                .filter(|s| !paths.current_pointer_file(&s.id).exists())
                .map(|s| s.name.as_str())
                .collect();
            if missing.is_empty() {
                checks.push(DoctorCheckItem {
                    id: "runtime_base".into(),
                    title: "研发底座与共享环境变量".into(),
                    status: DoctorStatus::Ok,
                    detail: format!(
                        "已就绪（{} 个底座 · {} 个团队环境变量）",
                        runtime_entries.len(),
                        cat.shared_env.len()
                    ),
                    fixable: false,
                });
            } else {
                checks.push(DoctorCheckItem {
                    id: "runtime_base".into(),
                    title: "研发底座与共享环境变量".into(),
                    status: DoctorStatus::Warning,
                    detail: format!("待安装底座: {}", missing.join(", ")),
                    fixable: true,
                });
            }
        }
    }

    // 5. Port conflicts check for stopped services
    let mut seen_ports = HashSet::new();
    let mut conflict_ports = Vec::new();
    for (id, ports) in system_ports {
        let is_managed_running = telemetry
            .get(id)
            .and_then(|t| t.state)
            .map(|s| {
                matches!(
                    s,
                    kitbar_protocol::ipc::SystemRunState::Running
                        | kitbar_protocol::ipc::SystemRunState::Starting
                        | kitbar_protocol::ipc::SystemRunState::Degraded
                )
            })
            .unwrap_or(false);
        if is_managed_running {
            continue;
        }
        for port in ports {
            if seen_ports.insert(*port) && TcpListener::bind(("127.0.0.1", *port)).is_err() {
                conflict_ports.push(format!("{port} ({id})"));
            }
        }
    }
    checks.push(if conflict_ports.is_empty() {
        DoctorCheckItem {
            id: "ports".into(),
            title: "本地端口冲突检测".into(),
            status: DoctorStatus::Ok,
            detail: "所有声明端口可用，无外部占用冲突".into(),
            fixable: false,
        }
    } else {
        DoctorCheckItem {
            id: "ports".into(),
            title: "本地端口冲突检测".into(),
            status: DoctorStatus::Error,
            detail: format!("端口已被本机其他进程占用: {}", conflict_ports.join(", ")),
            fixable: false,
        }
    });

    let overall = if checks.iter().any(|c| c.status == DoctorStatus::Error) {
        DoctorStatus::Error
    } else if checks.iter().any(|c| c.status == DoctorStatus::Warning) {
        DoctorStatus::Warning
    } else {
        DoctorStatus::Ok
    };

    DoctorReport {
        overall,
        checked_at: Utc::now(),
        checks,
    }
}

pub fn apply_path_shim_fix(paths: &KitbarPaths) -> Result<bool> {
    let bin_dir = paths.bin_dir();
    fs::create_dir_all(&bin_dir)?;

    #[cfg(unix)]
    {
        let Some(home) = dirs::home_dir() else {
            return Ok(false);
        };
        let export_line = format!(
            "\n# Added by Kitbar\nexport PATH=\"{}:$PATH\"\n",
            bin_dir.display()
        );
        let marker = bin_dir.to_string_lossy().to_string();
        let mut modified = false;
        for rc_name in [".zshrc", ".bashrc"] {
            let rc_path = home.join(rc_name);
            if rc_path.exists() {
                let content = fs::read_to_string(&rc_path)?;
                if !content.contains(&marker) {
                    let mut next = content;
                    next.push_str(&export_line);
                    atomic_write(&rc_path, next.as_bytes())?;
                    modified = true;
                }
            }
        }
        if !modified && !home.join(".zshrc").exists() && !home.join(".bashrc").exists() {
            atomic_write(&home.join(".zshrc"), export_line.as_bytes())?;
            modified = true;
        }
        if modified {
            crate::env::refresh_system_path_cache();
        }
        Ok(modified)
    }

    #[cfg(windows)]
    {
        let bin_dir_str = bin_dir.to_string_lossy().to_string();
        let current = read_windows_user_path()?;
        let Some(updated) = append_windows_path_entry(&current, &bin_dir_str) else {
            return Ok(false);
        };
        write_windows_user_path(&updated)?;
        crate::env::refresh_system_path_cache();
        Ok(true)
    }
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn read_windows_user_path() -> Result<String> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Environment]::GetEnvironmentVariable('Path', 'User')",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| crate::error::KitbarError::Io(e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(crate::error::KitbarError::Io(std::io::Error::other(
            format!("读取 Windows 用户 PATH 失败: {}", stderr.trim()),
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout)
        .trim_end_matches(['\r', '\n'])
        .to_string())
}

#[cfg(windows)]
fn write_windows_user_path(new_path: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    let output = Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "[Environment]::SetEnvironmentVariable('Path', $env:KITBAR_NEW_USER_PATH, 'User')",
        ])
        .env("KITBAR_NEW_USER_PATH", new_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| crate::error::KitbarError::Io(e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(crate::error::KitbarError::Io(std::io::Error::other(
            format!("写入 Windows 用户 PATH 失败: {}", stderr.trim()),
        )));
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn normalize_windows_path_entry(entry: &str) -> String {
    entry
        .trim()
        .trim_matches('"')
        .trim_end_matches(['\\', '/'])
        .to_ascii_lowercase()
}

#[cfg(any(windows, test))]
fn windows_path_contains(current_path: &str, target: &str) -> bool {
    let norm_target = normalize_windows_path_entry(target);
    if norm_target.is_empty() {
        return false;
    }
    current_path
        .split(';')
        .any(|item| normalize_windows_path_entry(item) == norm_target)
}

#[cfg(any(windows, test))]
fn append_windows_path_entry(current_path: &str, target: &str) -> Option<String> {
    let trimmed_target = target.trim();
    if trimmed_target.is_empty() || windows_path_contains(current_path, trimmed_target) {
        return None;
    }
    let trimmed_current = current_path.trim();
    if trimmed_current.is_empty() {
        return Some(trimmed_target.to_string());
    }
    let sep = if trimmed_current.ends_with(';') {
        ""
    } else {
        ";"
    };
    Some(format!("{trimmed_current}{sep}{trimmed_target}"))
}

fn is_dir_in_path(target: &std::path::Path) -> bool {
    let canon_target = fs::canonicalize(target).unwrap_or_else(|_| target.to_path_buf());
    let in_effective_path = crate::env::system_path_entries().into_iter().any(|p| {
        if p == target {
            return true;
        }
        fs::canonicalize(&p)
            .map(|c| c == canon_target)
            .unwrap_or(false)
    });
    #[cfg(unix)]
    {
        if in_effective_path {
            return true;
        }
        if let Some(home) = dirs::home_dir() {
            let marker = target.to_string_lossy().to_string();
            for rc_name in [".zshrc", ".bashrc", ".zprofile"] {
                if let Ok(content) = fs::read_to_string(home.join(rc_name)) {
                    if content.contains(&marker) {
                        return true;
                    }
                }
            }
        }
        false
    }

    #[cfg(windows)]
    {
        if in_effective_path {
            return true;
        }
        let target_str = target.to_string_lossy();
        read_windows_user_path()
            .map(|user_path| windows_path_contains(&user_path, &target_str))
            .unwrap_or(false)
    }

    #[cfg(not(any(unix, windows)))]
    {
        in_effective_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_path_helpers_deduplicate_case_and_trailing_slash() {
        let existing = r"C:\Windows\System32;c:\users\dev\appdata\local\kitbar\bin\";
        assert!(windows_path_contains(
            existing,
            r"C:\Users\Dev\AppData\Local\Kitbar\bin"
        ));
        assert_eq!(
            append_windows_path_entry(existing, r"C:\Users\Dev\AppData\Local\Kitbar\bin"),
            None
        );
        assert_eq!(
            append_windows_path_entry(
                r"C:\Windows\System32",
                r"C:\Users\Dev\AppData\Local\Kitbar\bin"
            ),
            Some(r"C:\Windows\System32;C:\Users\Dev\AppData\Local\Kitbar\bin".to_string())
        );
        assert_eq!(
            append_windows_path_entry("", r"C:\Users\Dev\AppData\Local\Kitbar\bin"),
            Some(r"C:\Users\Dev\AppData\Local\Kitbar\bin".to_string())
        );
    }
}
