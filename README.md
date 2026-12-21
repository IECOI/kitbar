# Kitbar

跨平台（macOS / Windows / Linux）团队内部研发系统统一管理工具——参考 QoderWake “打开即就绪 + 后台守护进程”理念，**只保留 Toolbar（菜单栏 / 系统托盘）**，通过无 Git 权限的 **Artifact-First HTTP Registry** 统一纳管团队常驻服务（`daemon`）、自研命令行（`cli`）与共享研发底座（`runtime`）。

- **下载首页（GitHub Pages）**：https://iecoi.github.io/kitbar/
- **安装包与更新清单（Releases）**：https://github.com/IECOI/kitbar/releases
- **详细架构规划**：[docs/PLAN.md](./docs/PLAN.md)

## 快速开始（本地零依赖端到端体验）

1. **安装前端依赖**
   ```bash
   pnpm install
   ```

2. **启动本地 Mock HTTP Registry**（提供 `demo-env`、`demo-gateway v1.0.0`、`demo-cli`）
   ```bash
   pnpm mock:registry
   ```

3. **运行 Kitbar 桌面端（纯菜单栏 / 托盘模式）**
   ```bash
   # 先编译守护进程 kitbard（供开发模式拉起）
   cargo build -p kitbard -p kitbar-cli

   # 启动纯托盘应用（macOS 不进 Dock，仅驻留顶部菜单栏）
   pnpm dev:desktop
   ```

4. **模拟热升级与一键回滚**
   ```bash
   # 将 Mock Registry 中的 demo-gateway 切换到 v1.1.0
   node examples/mock-registry/toggle-version.mjs 1.1.0
   ```
   随后在托盘弹窗点击同步并升级（或进入详情页一键回滚）。

## 常用 CLI 命令

```bash
# 查看状态 / 同步 / 升级 / 回滚 / 分支与版本管理 / Release Notes / 环境体检 / 彻底退出
kitbar status
kitbar sync
kitbar upgrade demo-gateway
kitbar rollback demo-gateway
kitbar branch demo-gateway beta          # 将 demo-gateway 切换到 beta 分支并立即应用
kitbar branch demo-gateway --reset       # 恢复跟随团队默认通道
kitbar releases demo-gateway             # 列出可用版本与更新摘要
kitbar notes demo-gateway 1.2.0-beta.1   # 查看指定版本完整 Release Notes
kitbar switch demo-gateway 1.0.0         # 切换到任意指定版本
kitbar doctor
kitbar shutdown
```

## 客户端发版与自动更新

Kitbar 客户端已集成 `tauri-plugin-updater` 与 GitHub Actions 四平台发布流水线（`.github/workflows/release.yml`）。配置签名密钥、递增版本（`pnpm release:bump <version>`）及发版流程详见 [docs/RELEASE.md](./docs/RELEASE.md)。

## 三平台构建前置依赖

- **macOS**：Xcode Command Line Tools
- **Windows**：MSVC 工具链 + WebView2 Runtime（使用 NTFS Junction，无需管理员权限）
- **Linux**：`libayatana-appindicator3-dev`（或 `libappindicator3-dev`）、`libwebkit2gtk-4.1-dev`、`libssl-dev`

## 验证门禁

```bash
cargo test --workspace
cargo check --workspace
pnpm --filter @kitbar/desktop typecheck && pnpm --filter @kitbar/desktop build
```
