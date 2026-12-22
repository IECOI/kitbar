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
        let (current, value_type) = read_windows_user_path()?;
        let Some(updated) = append_windows_path_entry(&current, &bin_dir_str) else {
            return Ok(false);
        };
        write_windows_user_path(&updated, value_type)?;
        broadcast_windows_env_change();
        crate::env::refresh_system_path_cache();
        Ok(true)
    }
}

#[cfg(windows)]
struct OwnedRegKey(windows_sys::Win32::System::Registry::HKEY);

#[cfg(windows)]
impl Drop for OwnedRegKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was opened via `RegOpenKeyExW` and has not been closed yet.
            unsafe {
                windows_sys::Win32::System::Registry::RegCloseKey(self.0);
            }
        }
    }
}

#[cfg(windows)]
fn to_wide_null(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Reads raw (unexpanded) `HKCU\Environment\Path` and its registry value type (`REG_EXPAND_SZ` or `REG_SZ`).
#[cfg(windows)]
fn read_windows_user_path() -> Result<(String, windows_sys::Win32::System::Registry::REG_VALUE_TYPE)>
{
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_EXPAND_SZ,
        REG_SZ, REG_VALUE_TYPE,
    };

    let subkey = to_wide_null("Environment");
    let value_name = to_wide_null("Path");
    let mut raw_key: HKEY = std::ptr::null_mut();

    // SAFETY: `subkey` is null-terminated UTF-16 and `raw_key` is a valid out-pointer.
    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut raw_key,
        )
    };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok((String::new(), REG_EXPAND_SZ));
    }
    if open_status != ERROR_SUCCESS {
        return Err(crate::error::KitbarError::Io(
            std::io::Error::from_raw_os_error(open_status as i32),
        ));
    }
    let key = OwnedRegKey(raw_key);

    let mut value_type: REG_VALUE_TYPE = 0;
    let mut data_len: u32 = 0;
    // SAFETY: Querying required buffer size with null `lpdata` is documented by Win32.
    let size_status = unsafe {
        RegQueryValueExW(
            key.0,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            std::ptr::null_mut(),
            &mut data_len,
        )
    };
    if size_status == ERROR_FILE_NOT_FOUND {
        return Ok((String::new(), REG_EXPAND_SZ));
    }
    if size_status != ERROR_SUCCESS && size_status != ERROR_MORE_DATA {
        return Err(crate::error::KitbarError::Io(
            std::io::Error::from_raw_os_error(size_status as i32),
        ));
    }

    let unit_count = (data_len as usize).div_ceil(2);
    let mut buf = vec![0u16; unit_count.max(1)];
    let mut actual_bytes = (buf.len() * 2) as u32;
    // SAFETY: `buf` is allocated with `actual_bytes` capacity and `value_name` is null-terminated.
    let read_status = unsafe {
        RegQueryValueExW(
            key.0,
            value_name.as_ptr(),
            std::ptr::null(),
            &mut value_type,
            buf.as_mut_ptr() as *mut u8,
            &mut actual_bytes,
        )
    };
    if read_status != ERROR_SUCCESS {
        return Err(crate::error::KitbarError::Io(
            std::io::Error::from_raw_os_error(read_status as i32),
        ));
    }

    let returned_units = (actual_bytes as usize) / 2;
    let slice = &buf[..returned_units.min(buf.len())];
    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    let decoded = String::from_utf16_lossy(&slice[..end]);
    let normalized_type = if value_type == REG_SZ {
        REG_SZ
    } else {
        REG_EXPAND_SZ
    };
    Ok((decoded, normalized_type))
}

#[cfg(windows)]
fn write_windows_user_path(
    new_path: &str,
    value_type: windows_sys::Win32::System::Registry::REG_VALUE_TYPE,
) -> Result<()> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
    };

    let subkey = to_wide_null("Environment");
    let value_name = to_wide_null("Path");
    let wide_val = to_wide_null(new_path);
    let mut raw_key: HKEY = std::ptr::null_mut();

    // SAFETY: `subkey` is null-terminated UTF-16 and `raw_key` is a valid out-pointer.
    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut raw_key,
        )
    };
    if open_status != ERROR_SUCCESS {
        return Err(crate::error::KitbarError::Io(
            std::io::Error::from_raw_os_error(open_status as i32),
        ));
    }
    let key = OwnedRegKey(raw_key);

    let byte_len = (wide_val.len() * 2) as u32;
    // SAFETY: `wide_val` is null-terminated UTF-16 with length `byte_len` bytes.
    let set_status = unsafe {
        RegSetValueExW(
            key.0,
            value_name.as_ptr(),
            0,
            value_type,
            wide_val.as_ptr() as *const u8,
            byte_len,
        )
    };
    if set_status != ERROR_SUCCESS {
        return Err(crate::error::KitbarError::Io(
            std::io::Error::from_raw_os_error(set_status as i32),
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn broadcast_windows_env_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };

    let env_name = to_wide_null("Environment");
    let mut result: usize = 0;
    // SAFETY: `env_name` is null-terminated UTF-16 and `SMTO_ABORTIFHUNG` prevents hanging if a window is unresponsive.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            env_name.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            2000,
            &mut result,
        );
    }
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
            .map(|(user_path, _)| windows_path_contains(&user_path, &target_str))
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

    #[test]
    fn windows_path_helpers_preserve_expand_vars_and_non_ascii_paths() {
        let existing = r"%USERPROFILE%\bin;C:\Users\张三\工具;";
        let target = r"C:\Users\张三\AppData\Local\Kitbar\bin";
        let updated = append_windows_path_entry(existing, target).expect("should append");
        assert_eq!(
            updated,
            r"%USERPROFILE%\bin;C:\Users\张三\工具;C:\Users\张三\AppData\Local\Kitbar\bin"
        );
        assert!(windows_path_contains(&updated, target));
        assert!(windows_path_contains(&updated, r"%USERPROFILE%\bin"));
    }
}
