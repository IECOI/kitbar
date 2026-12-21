---
name: kitbar-release-and-ci
description: Engineering rules for Kitbar's Tauri v2 self-updater, sidecar bundling, GitHub Actions CI/Release/Pages workflows, signing secrets, and GitHub Flow releases.
---

# Kitbar Release, Auto-Updater & CI/CD

Use this skill whenever modifying `apps/desktop/src-tauri/src/updater.rs`, `apps/desktop/src-tauri/tauri*.conf.json`, `scripts/prepare-sidecars.mjs`, `scripts/prepare-ci-config.mjs`, `scripts/bump-version.mjs`, or `.github/workflows/*.yml`.

## 1. Tauri Config Layering

- Keep `externalBin` (`binaries/kitbard`, `binaries/kitbar`) and `createUpdaterArtifacts: true` **only** in `apps/desktop/src-tauri/tauri.release.conf.json`, never in base `tauri.conf.json`.
  - Why: fresh checkouts must pass `cargo check --workspace`, `cargo test --workspace`, and `pnpm dev:desktop` without pre-built sidecars or signing keys.
- Leave `plugins.updater.pubkey` empty in base `tauri.conf.json` until a public key is intentionally committed; CI overlays it via `scripts/prepare-ci-config.mjs` into gitignored `tauri.ci.conf.json`.

## 2. Sidecar Staging

- Always build and stage `kitbard` and `kitbar` via `node scripts/prepare-sidecars.mjs --target <triple>` into `apps/desktop/src-tauri/binaries/` (gitignored).
- Never commit compiled sidecar binaries or `tauri.ci.conf.json`.

## 3. GitHub Actions Secrets & Env Traps

- **Repository Secrets scope**: `TAURI_SIGNING_PRIVATE_KEY` (and optional `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`) must be stored in **Repository secrets**, not Environment secrets or Variables.
- **Public key**: commit `plugins.updater.pubkey` in `tauri.conf.json` or provide `TAURI_SIGNING_PUBLIC_KEY` in Repository secrets/variables. `scripts/prepare-ci-config.mjs` intentionally fails fast if either key is missing so unsigned `latest.json` files are never published.
- **Optional Apple signing secrets**: **NEVER** pass `APPLE_CERTIFICATE: ${{ secrets.APPLE_CERTIFICATE }}` directly inside `env:` of the `tauri-action` step. When unset, GitHub Actions expands it to `""`, causing `tauri-bundler` to invoke `security import -f pkcs12` and fail with `Unable to decode the provided data`.
  - Always gate optional secrets in a preceding `shell: bash` step: check `[ -n "$_APPLE_CERTIFICATE" ]` and only append non-empty vars to `$GITHUB_ENV` using unique heredoc delimiters.
- **Signing key clipboard trap (zsh)**: Tauri key files have no trailing newline; copying `cat ~/.tauri/kitbar.key` in macOS `zsh` appends a trailing `%` (ASCII 37, offset 348) and breaks base64 decoding after the full build finishes. Always copy keys via `pbcopy < ~/.tauri/kitbar.key` (and `pbcopy < ~/.tauri/kitbar.key.pub`).
- **Unsigned macOS Gatekeeper warning**: without `APPLE_CERTIFICATE` and notarization, browser-downloaded DMGs carry `com.apple.quarantine` and show "已损坏，无法打开". Users can clear it once with `xattr -cr /Applications/Kitbar.app` after dragging `Kitbar.app` into `/Applications`.

## 4. Atomic Multi-Platform Release & `latest.json`

- In `.github/workflows/release.yml`, set `releaseDraft: true` on `publish-tauri` across all 4 matrix targets (`aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-pc-windows-msvc`, `x86_64-unknown-linux-gnu`) so partial uploads never appear live.
- Run a `finalize-release` job (`needs: [verify, publish-tauri]`) that locates the draft via `GET /repos/{owner}/{repo}/releases` (NOT `/releases/tags/:tag`, which omits drafts) and `PATCH`es `{"draft": false, "prerelease": ...}`.
- **Re-triggering an unpublished failed tag**: if a release run fails before publishing and needs a fresh run across all 4 targets, delete the remote tag first (`git push origin :refs/tags/vX.Y.Z`) before recreating and pushing the annotated tag (`git tag -a vX.Y.Z -m "Kitbar vX.Y.Z" && git push origin vX.Y.Z`) so GitHub reliably emits a fresh tag-push event.
- **Windows sidecar runtime guard**: keep the `windows-latest` CI step that runs `dumpbin /dependents` on `kitbard.exe` and `kitbar.exe` to fail fast if either binary re-introduces a dynamic dependency on `VCRUNTIME140*.dll`.

## 5. Safe Self-Updater Daemon Handoff

- Always split the Tauri v2 updater flow in `apps/desktop/src-tauri/src/updater.rs`:
  1. `update.download(on_chunk, on_finish)` — downloads package and verifies Ed25519 signature.
  2. `crate::stop_daemon_before_exit(bridge, true).await` — stops `kitbard` and all managed child process trees to release file locks and ports (critical on Windows).
  3. `update.install(bytes)` — replaces application binaries.
  4. `app.restart()` — relaunches Kitbar.
- Keep `daemon_bridge::ensure_daemon_running` checking `hello.daemon_version != env!("CARGO_PKG_VERSION")` so stale background daemons are automatically replaced after upgrades.

## 6. Release Sequence (GitHub Flow)

1. Branch from latest `main`: `git checkout -b chore/release-vX.Y.Z`
2. Bump versions across `Cargo.toml`, `package.json`, `apps/desktop/package.json`, and `apps/desktop/src-tauri/tauri.conf.json`:
   ```bash
   pnpm release:bump X.Y.Z
   cargo check --workspace
   ```
   (Running `cargo check --workspace` refreshes `Cargo.lock` so it stays in sync with the bumped workspace version.)
3. Commit the 4 version files plus updated `Cargo.lock`, push the branch, open a PR targeting `main`, and wait for all 3 CI checks (`ubuntu-22.04`, `macos-latest`, `windows-latest`) to pass.
4. Merge the PR into `main`, then pull `main`, create annotated tag `git tag -a vX.Y.Z -m "Kitbar vX.Y.Z"`, and push `git push origin vX.Y.Z` to trigger `.github/workflows/release.yml`.
