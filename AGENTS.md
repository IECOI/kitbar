# Kitbar Project Rules (`AGENTS.md`)

This repository implements **Kitbar** — a cross-platform (macOS, Windows, Linux), toolbar-only developer & team systems manager built with **Tauri v2**, a **headless Rust daemon (`kitbard`)**, and a **React + TypeScript + Tailwind CSS** popover UI.

Reference architecture & roadmap: [`docs/PLAN.md`](./docs/PLAN.md).

---

## 1. Naming & Local Isolation Contract

- **Desktop tray app**: `Kitbar` (`apps/desktop`)
- **Headless daemon**: `kitbard` (`crates/kitbard`)
- **Terminal CLI**: `kitbar` (`crates/kitbar-cli`)
- **Isolated data root** (never pollute global `/usr/local/bin` or system runtimes):
  - macOS / Linux: `~/.kitbar/`
  - Windows: `%LOCALAPPDATA%\Kitbar\`
- **Canonical layout**: `config.toml`, `state.json`, `run/`, `bin/`, `runtimes/`, `systems/<id>/{releases/<ver>,current,data,logs}/`, `cache/`.

---

## 2. Non-Negotiable Architectural Invariants

1. **Pure Toolbar UX (No Heavy Main Window)**
   - macOS uses `ActivationPolicy::Accessory` (never appear in Dock or `Cmd+Tab`).
   - Windows & Linux set `skip_taskbar(true)` (tray-only presence).
   - Closing or blurring the Popover hides it instead of terminating `kitbard`.
   - Popover UI is fixed **360px × 480px**, **Simplified Chinese (简体中文)**, **fixed Light theme**, with all secondary views (detail/logs, Doctor, settings) switching inline inside the Popover.

2. **Zero-Git Distribution (`Artifact-First`)**
   - Team members may not have Git access or Git installed. **Never** depend on `git clone`, SSH keys, or local source compilation on the client side.
   - Sync exclusively via HTTP/OSS Registry (`catalog.json` + `manifest.json` + prebuilt platform archives + SHA256 verification).
   - Support offline cache fallback (`cache/registry/`) and opt-in `dev_override` in `config.toml`.

3. **Zero Orphan / Zombie Processes**
   - Unix (`macOS` / `Linux`): spawn managed services in their own process group (`process_group(0)`) and tear down via `killpg` (`SIGTERM` → graceful timeout → `SIGKILL`).
   - Windows: attach every managed service to a dedicated Win32 Job Object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`.
   - Quitting Kitbar from the UI/tray defaults to stopping `kitbard` and all managed child process trees (`keep_daemon_on_quit = false`).

4. **Immutable Version Slots & Safe Rollback**
   - Always extract new releases into `systems/<id>/releases/<new_version>/` before stopping the previous version, then atomically swap `current` (and update `bin/` CLI shims).
   - Preserve `systems/<id>/data/` across upgrades and rollbacks.

5. **Three-Platform Discipline (macOS / Windows / Linux)**
   - Isolate OS-specific code behind `#[cfg(unix)]`, `#[cfg(windows)]`, and `#[cfg(target_os = ...)]` modules.
   - Local IPC must avoid TCP ports: use Unix Domain Socket (`~/.kitbar/run/kitbard.sock`) on macOS/Linux and Named Pipe (`\\.\pipe\kitbard`) on Windows.

6. **Uniform Managed Kinds (`kitbar-protocol`)**
   - Support `daemon` (background services / web consoles / gateways), `cli` (team CLI tools via `~/.kitbar/bin` shims), and `runtime` (shared portable runtimes, `shared_env`, internal CA certs, idempotent `bootstrap` hooks).

---

## 3. Code Quality & Verification Gates

- Read relevant skills in `.agents/skills/` before modifying Tauri tray/IPC/capabilities, Rust concurrency/error handling, CI/Release workflows or self-updater code (`.agents/skills/kitbar-release-and-ci/`), or Popover UI components.
- Never commit hardcoded personal or username-specific absolute paths (e.g., `/Users/<user>/...` or `C:\Users\<user>\...`) in repository docs, manifests, or examples — always use relative paths, `~`, or generic placeholders such as `<repo-root>`.
- Preserve unrelated comments and keep OS-specific unsafe blocks minimal and well-documented (`// SAFETY: ...`).
- Before claiming any implementation change is complete, run:
  ```bash
  cargo test --workspace
  cargo check --workspace
  pnpm --filter @kitbar/desktop typecheck && pnpm --filter @kitbar/desktop build
  ```

---

## 4. Git Branching, PR & Release Workflow (GitHub Flow)

- **`main` is protected and always releasable**: never commit or push directly to `main`.
- **Short-lived branches** created from the latest `main`:
  - `feat/<topic>` — new features
  - `fix/<topic>` — bug fixes
  - `chore/<topic>` — tooling, CI, dependencies, skills, and version bumps (`chore/release-vX.Y.Z`)
  - `docs/<topic>` — documentation and GitHub Pages (`site/`)
- **PR & CI Gate**: every change must go through a Pull Request targeting `main` and merge only after all three CI jobs pass (`Check (ubuntu-22.04)`, `Check (macos-latest)`, `Check (windows-latest)`).
- **Tag-based Releases**: after merging `chore/release-vX.Y.Z` to `main` and confirming CI is green, create an annotated tag `vX.Y.Z` on `main` and push the tag to trigger `.github/workflows/release.yml`. Create `release/vX.Y` maintenance branches only when hotfixing an older minor line.
- **Remote hygiene**: never hardcode personal SSH host aliases or user paths in repository scripts or configs; configure local `origin` per developer environment.
