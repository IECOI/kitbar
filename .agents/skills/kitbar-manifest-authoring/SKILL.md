---
name: kitbar-manifest-authoring
description: Guide for onboarding internal team systems (daemon services, CLI toolkits, and portable runtimes/env bases) into Kitbar using Artifact-First HTTP Registry manifests without requiring Git access on client machines.
---

# Kitbar Manifest & Team System Onboarding Guide

Use this skill when adding demo fixtures (`examples/mock-registry`) or onboarding real internal team systems into Kitbar's declarative registry.

## 1. Zero-Git Distribution Principle

- Client machines **must never** run `git`, require SSH keys, or build from source.
- CI builds platform archives per release tag, computes SHA256 checksums, writes `<version>/manifest.json`, and updates the channel's `catalog.json`.

## 2. `catalog.json` Authoring Checklist

- Top-level fields:
  - `schema_version`: `"1"`
  - `team`: Team display identifier (e.g., `"IM-Engineering"`)
  - `channel`: Default channel name (e.g., `"stable"`)
  - `available_channels`: Optional list of global team channels selectable in Settings (e.g., `["stable", "beta"]`)
  - `shared_env`: Key-value pairs injected into all managed `daemon`, `cli`, and `runtime` contexts.
  - `systems[]`: Array of `CatalogSystemEntry`:
    - `id`: kebab-case unique ID (e.g., `"im-local-gateway"`)
    - `kind`: `"runtime"` | `"daemon"` | `"cli"`
    - `latest_version` & `min_supported_version`: valid SemVer strings
    - `auto_start`: `true` for required bases (`runtime`) and always-on services (`daemon`)
    - `depends_on`: array of prerequisite system IDs (topologically started before dependents)
    - `manifest_url`: HTTPS (or local mock HTTP) URL to immutable version `manifest.json`
    - `default_branch`: Optional fallback branch name when no team/system override applies
    - `branches`: Optional map of branch name (`"stable"`, `"beta"`, `"feat/..."`) -> `{ label?, description?, latest_version, min_supported_version?, manifest_url, stability? }`
    - `releases[]`: Optional version history list `[{ version, branch, manifest_url, published_at?, release_notes?, yanked? }]` for version switching and Release Notes display

## 3. `manifest.json` Rules by `kind`

### Common Rules
- Optional release metadata: `branch`, `published_at` (RFC3339), and `release_notes` (`{ summary, highlights[], breaking_changes[], body?, url? }`).
- Provide `artifacts` keyed by platform triple: `darwin-arm64`, `darwin-x64`, `windows-x64`, `linux-x64`.
- Every artifact must include `url` and lowercase hex `sha256`.
- Supported variable placeholders inside `env`, `args`, `env_exports`, `bootstrap`:
  - `${KITBAR_DATA_DIR}` → persistent `systems/<id>/data` (survives upgrades & rollbacks)
  - `${KITBAR_SYSTEM_CURRENT}` → active `systems/<id>/current` directory
  - `${KITBAR_BIN_DIR}` → `~/.kitbar/bin` (or Windows equivalent)

### `kind: "daemon"`
- Must declare `service.command` (relative to `current/`), `args`, `ports` (used by Doctor conflict checks), `restart_policy`, and `healthcheck` (`http` or `tcp`).
- `bootstrap[]` hooks must be **idempotent** (safe to re-run across restarts/upgrades).
- Recommended: provide `actions[]` with `{ "type": "open_url", ... }` when the daemon serves a local Web UI.

### `kind: "cli"`
- Declare `shims[]` (`name`, `target`, optional `default_args`) so `kitbar-core` exposes `<name>` inside `~/.kitbar/bin/`.
- Prefer `actions[]` with `{ "type": "copy_text", ... }` for quick terminal command copy.

### `kind: "runtime"`
- Declare `env_exports` and/or `path_exports` to standardize Node/Python/uv versions, internal CA certificates (`NODE_EXTRA_CA_CERTS`, `SSL_CERT_FILE`), and shared configs.
- `bootstrap[]` can generate or verify local non-secret team configs inside `${KITBAR_DATA_DIR}`.

## 4. Service Behavior Requirements

- Read port/config via flags or env vars injected by Kitbar; avoid hardcoded global paths.
- Handle `SIGTERM` (Unix) / console close gracefully and flush logs to stdout/stderr (captured and rotated by `kitbard`).
- Expose a fast `/healthz` endpoint (returning `200 OK` within 2s) or listening TCP socket for reliable status lights in the toolbar.
