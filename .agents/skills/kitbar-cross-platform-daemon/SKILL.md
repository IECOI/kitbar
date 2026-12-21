---
name: kitbar-cross-platform-daemon
description: Cross-platform engineering patterns and pitfall checklist for Kitbar's headless daemon (kitbard), local IPC, process-tree cleanup, atomic version slots, and three-platform Tauri v2 tray Popover across macOS, Windows, and Linux.
---

# Kitbar Cross-Platform Daemon & Tray Engineering

Use this skill whenever implementing or modifying `crates/kitbar-core`, `crates/kitbard`, or `apps/desktop/src-tauri`.

## 1. Local IPC Transport (Zero TCP Ports)

- **Protocol**: Newline-delimited JSON-RPC 2.0 (NDJSON) with bidirectional support (requests/responses + server-pushed state events).
- **macOS / Linux**:
  - Socket path: `~/.kitbar/run/kitbard.sock` (directory `0700`, socket `0600`).
  - Before binding, acquire an exclusive non-blocking file lock on `~/.kitbar/run/kitbard.lock`. Only remove a stale `kitbard.sock` *after* successfully acquiring the lock.
- **Windows**:
  - Named Pipe path: `\\.\pipe\kitbard` (via `tokio::net::windows::named_pipe`).
  - Restrict pipe DACL/security to current user when adding security hardening; handle `ERROR_PIPE_BUSY` with short backoff on the client side.

## 2. Process Tree Supervision (Zero Zombies)

Every `daemon` service launched by `kitbard` must guarantee full child + grandchild cleanup on stop, upgrade, or daemon shutdown.

- **Unix (`#[cfg(unix)]`)**:
  - Configure `std::os::unix::process::CommandExt::process_group(0)` (or tokio's `Command::process_group(0)`) so `pgid == child.pid`.
  - On shutdown:
    1. Send `SIGTERM` to `-pgid` (`nix::sys::signal::killpg` or `libc::kill(-(pid as i32), libc::SIGTERM)`).
    2. Poll/wait up to `graceful_shutdown_ms` (default `5000`).
    3. If still alive, send `SIGKILL` to `-pgid` and `waitpid` to reap zombies.
- **Windows (`#[cfg(windows)]`)**:
  - Create a Win32 Job Object (`CreateJobObjectW`) with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` via `SetInformationJobObject` (`JobObjectExtendedLimitInformation`).
  - Assign the spawned process handle (`AssignProcessToJobObject`) immediately after spawn.
  - Keep the `HANDLE` wrapped in an RAII `OwnedJobHandle` (`Drop` closes handle safely); closing the handle terminates the entire process tree atomically.
  - Document every `unsafe` Win32 FFI block with a `// SAFETY:` comment.

## 3. Immutable Slots, Atomic Switching & CLI Shims

- Never overwrite files in an active `releases/<version>/` directory.
- Upgrade flow:
  1. Download archive to `cache/downloads/`, verify `sha256`.
  2. Extract into `systems/<id>/releases/<new_version>/`.
  3. Stop old `daemon` process (wait for port release if ports are declared).
  4. Atomically update `systems/<id>/current` (Unix symlink swap via temp symlink + `rename`; Windows junction or atomic `current.txt` pointer + shim update so non-admin Windows users never hit symlink privilege errors).
  5. Regenerate CLI wrappers in `bin/`:
     - Unix: executable shell wrapper or symlink (`chmod +x`) that injects `shared_env` + `runtime` env before `exec`.
     - Windows: `.cmd` wrapper script in `%LOCALAPPDATA%\Kitbar\bin\<shim>.cmd` forwarding `%*`.

## 4. Three-Platform Tauri v2 Pure Toolbar Behavior

- **macOS (`#[cfg(target_os = "macos")]`)**:
  - Call `app.set_activation_policy(tauri::ActivationPolicy::Accessory)` during setup so no Dock icon or `Cmd+Tab` entry appears.
  - Anchor Popover horizontally centered beneath the tray icon rect; clamp within screen work area.
- **Windows (`#[cfg(target_os = "windows")]`)**:
  - Window config: `visible: false`, `decorations: false`, `skipTaskbar: true`, `alwaysOnTop: true`, `resizable: false`.
  - Anchor Popover above the bottom-right tray icon (or relative to taskbar edge based on tray icon coordinates).
- **Linux (`#[cfg(target_os = "linux")]`)**:
  - Requires `libayatana-appindicator3-dev` (or `libappindicator3-dev`) + `libwebkit2gtk-4.1-dev` for builds; document in README/CI.
  - Many Linux WMs/DEs omit accurate tray icon bounding boxes on click. Always fall back gracefully (e.g., cursor position or top-right/bottom-right work-area corner) if `tray_rect` returns `None` or `(0, 0)`.
- **Focus & Close Behavior**:
  - Intercept `WindowEvent::CloseRequested` and call `api.prevent_close(); window.hide();`.
  - Hide on `WindowEvent::Focused(false)` unless the user toggled **Pin** mode in the Popover header.
  - On explicit "退出 Kitbar" action: if `keep_daemon_on_quit == false` (default), send `shutdown_daemon` over IPC and wait briefly for confirmation before `app.exit(0)`.

## 5. Windows & Linux Cross-Platform Compilation Pre-check

Because local macOS/Linux builds do not compile `#[cfg(windows)]` branches, verify the following before opening a PR:

- **`windows-sys` feature gates**: before adding or using any `windows_sys::Win32::*` symbol, grep its definition in `~/.cargo/registry/src/.../windows-sys-*` to confirm every `#[cfg(feature = "...")]` prerequisite is enabled in root `Cargo.toml` (for example, `CreateJobObjectW` requires `Win32_Security` in addition to `Win32_System_JobObjects`).
- **Condition-gate Unix-only imports and test helpers**: wrap imports used exclusively in Unix code or `#[cfg(unix)]` tests (e.g., `atomic_write`, `Duration`, `ProcessSupervisor`, `RestartPolicy`) with `#[cfg(unix)]` so Windows builds stay warning-free.
- **Avoid redundant imports & dependencies**: do not import `std::os::windows::io::AsRawHandle` when calling Tokio's inherent `Child::raw_handle()`, and remove unused crates from crate `Cargo.toml` manifests (e.g., `fs2` belongs only in `crates/kitbard`, not `crates/kitbar-core`).
- **Statically link VCRuntime in Windows sidecars**: standalone Windows sidecar binaries (`kitbard`, `kitbar-cli`) do not run `tauri-build`, so they must call `static_vcruntime::metabuild()` in `build.rs` to match `Kitbar.exe` and avoid `VCRUNTIME140.dll` errors on fresh Windows machines.
- **Windows case-insensitive env vars & path assertions**: look up `PATH` / `PATHEXT` case-insensitively on Windows, normalize appended `PATHEXT` extensions (leading `.` + lowercase), and compare `std::fs::canonicalize(...)` in cross-platform path tests rather than raw `PathBuf::eq` (avoids `.CMD` vs `.cmd` failures on Windows and `/var` symlink mismatches on macOS).

## 6. GUI-Launched PATH, Command Resolution & Spawn Diagnostics

- **Never call `std::env::set_var` in `kitbard`**: the multi-threaded Tokio daemon must lazily hydrate user shell `PATH` in `crates/kitbar-core/src/env.rs` (`OnceLock<RwLock<Option<Vec<PathBuf>>>>`, bounded-timeout `process_group(0)` shell probe with sentinel markers, prioritizing non-minimal/shell/Homebrew tool directories ahead of `/usr/bin`).
- **Apply `prepend_path_env` uniformly**: inject `extra_paths` (including the active manifest's own `path_exports`) ahead of hydrated system `PATH` for **both** `bootstrap` hooks and `daemon` service launches.
- **Resolve bare commands against child `env["PATH"]`**: always pass child `env` to `env::resolve_executable_in_env` before spawning so macOS, Linux, and Windows (`CreateProcessW`) behave consistently.
- **Log spawn failures cleanly**: on process or bootstrap spawn/timeout failures, write concise command-named lines to `kitbard.log` and per-system `service.log` / `bootstrap.log` without double error-wrapper prefixes (e.g. avoid nesting `拉起进程失败:` + `服务进程管理异常:`).
- **Doctor `path_shim` check**: inspect hydrated `system_path_entries()` (and Unix shell rc files `.zshrc` / `.bashrc` / `.zprofile`), and call `refresh_system_path_cache()` after `apply_path_shim_fix` mutates shell rc files.
