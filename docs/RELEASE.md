# Kitbar 客户端发版与自动更新指南

本文档说明如何为 **Kitbar 客户端本体**（`Kitbar` 桌面端 + 内置 `kitbard` 守护进程 + `kitbar` CLI）配置 Ed25519 签名密钥、GitHub Actions 自动构建发布流水线以及安全自动更新。

> 被 Kitbar 托管的业务系统（`daemon` / `cli` / `runtime`）更新流程见 [PLAN.md](./PLAN.md) 与 [examples/mock-registry](../examples/mock-registry)。

---

## 1. 一次性配置：生成自动更新签名密钥

Tauri v2 `tauri-plugin-updater` 强制校验更新包签名。在发布首个支持自动更新的版本前，生成一对 Ed25519 密钥：

```bash
pnpm --filter @kitbar/desktop tauri signer generate -w ~/.tauri/kitbar.key
```

命令会生成两个文件：
- 私钥：`~/.tauri/kitbar.key`（**切勿提交到 Git 仓库**，建议离线备份）
- 公钥：`~/.tauri/kitbar.key.pub`

### 配置 GitHub Secrets / Variables

打开仓库 **Settings → Secrets and variables → Actions**，添加以下配置：

| 类型                | 名称                                   | 必填   | 说明                                                           |
| :---------------- | :----------------------------------- | :--- | :----------------------------------------------------------- |
| Secret            | `TAURI_SIGNING_PRIVATE_KEY`          | 是    | `~/.tauri/kitbar.key` 文件的完整文本内容                              |
| Secret            | `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 否    | 若生成私钥时设置了密码，填入对应密码                                           |
| Secret 或 Variable | `TAURI_SIGNING_PUBLIC_KEY`           | 条件必填 | 若未写入 `tauri.conf.json`，则必须在此处配置 `~/.tauri/kitbar.key.pub` 内容 |

也可以直接把公钥内容提交到 `apps/desktop/src-tauri/tauri.conf.json` 的 `plugins.updater.pubkey` 字段中（公钥可公开，推荐方式）。

> 如果在 CI 中既没有 `TAURI_SIGNING_PUBLIC_KEY` 也没有填写 `tauri.conf.json` 中的 `pubkey`，`scripts/prepare-ci-config.mjs` 会主动中断构建，避免发布无法被客户端验证的 `latest.json`。

### 可选：macOS 代码签名与公证 Secrets

如需在 macOS 上消除 Gatekeeper 未签名提示，可额外配置：

- `APPLE_CERTIFICATE`（Base64 编码的 Developer ID Application `.p12`）
- `APPLE_CERTIFICATE_PASSWORD`
- `APPLE_SIGNING_IDENTITY`
- `APPLE_TEAM_ID`
- `APPLE_ID`
- `APPLE_PASSWORD`（App 专用密码）

未配置上述 Secret 时，Workflow 仍可完成打包与 `latest.json` 生成（仅提示未签名警告）。

---

## 2. 日常发版步骤（GitHub Flow）

1. **从最新 `main` 创建发版分支并统一递增版本号**（同步更新 `Cargo.toml`、`package.json`、`apps/desktop/package.json`、`apps/desktop/src-tauri/tauri.conf.json`）：

   ```bash
   git checkout main && git pull origin main
   git checkout -b chore/release-v0.2.0
   pnpm release:bump 0.2.0
   ```

   预发布版本（如 `0.2.0-beta.1`）会被 Release Workflow 自动标记为 `prerelease: true`。

2. **提交发版分支并通过 PR 合并至 `main`**：

   ```bash
   git add Cargo.toml package.json apps/desktop/package.json apps/desktop/src-tauri/tauri.conf.json
   git commit -m "chore(release): v0.2.0"
   git push -u origin chore/release-v0.2.0
   ```

   在 GitHub 创建 Pull Request 指向 `main`，等待三端 CI（`ubuntu-22.04` / `macos-latest` / `windows-latest`）全部通过后再合并。

3. **在 `main` 上打 Annotated Tag 并推送触发发版**：

   ```bash
   git checkout main && git pull origin main
   git tag -a v0.2.0 -m "Kitbar v0.2.0"
   git push origin v0.2.0
   ```

4. **观察 GitHub Actions**：
   - `.github/workflows/release.yml` 会先校验 Tag 与 `Cargo.toml` / `tauri.conf.json` 版本一致。
   - 并行构建 4 个目标平台：`aarch64-apple-darwin`、`x86_64-apple-darwin`、`x86_64-pc-windows-msvc`、`x86_64-unknown-linux-gnu`。
   - 每个平台先运行 `node scripts/prepare-sidecars.mjs --target <triple>` 编译并放置内置 sidecar（`kitbard` 与 `kitbar`），再由 `tauri-apps/tauri-action@v0` 签名打包上传至 Draft Release，全部完成后由 `finalize-release` 原子转正发布并附带 `latest.json`。

也可以在 GitHub Actions 页面手动触发 `Release` Workflow（默认生成 Draft Release 便于审核）。

---

## 3. 本地打包调试

如需在本地验证 sidecar 收集与 Release 打包：

```bash
# 仅构建当前平台 sidecar 并复制到 apps/desktop/src-tauri/binaries/
pnpm prepare:sidecars

# 完整构建当前平台 Release 包（会读取 src-tauri/tauri.release.conf.json）
pnpm build:release
```

`apps/desktop/src-tauri/binaries/` 与 `apps/desktop/src-tauri/tauri.ci.conf.json` 均已加入 `.gitignore`，不会污染仓库。

---

## 4. 客户端安全自动更新流程

客户端默认监听：

```text
https://github.com/IECOI/kitbar/releases/latest/download/latest.json
```

运行时可通过环境变量 `KITBAR_UPDATER_ENDPOINT` 覆盖更新源（如切换到内网镜像 OSS）。

更新执行顺序：
1. 启动 15 秒后静默检查一次更新，此后每 6 小时自动复查；也可通过托盘右键菜单「检查 Kitbar 更新」或「偏好设置 → Kitbar 客户端更新」手动触发。
2. 发现新版本后，主面板顶部与偏好设置页显示「立即更新 / 更新并重启」入口。
3. 点击更新后先下载完整安装包并完成 Ed25519 签名校验（期间推送进度条）。
4. 校验通过后，通过 IPC 通知 `kitbard` 优雅退出并清理所有托管子进程树（避免 Windows 文件锁或端口占用）。
5. 执行安装包替换并自动重启 Kitbar；重启后若检测到残留旧版 `kitbard`（版本与客户端不一致），会自动触发平滑切换并恢复托管服务。
6. 本地隔离目录（`~/.kitbar/` 或 `%LOCALAPPDATA%\Kitbar\`）中的配置、缓存与业务数据全程保留。
