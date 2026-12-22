## 变更说明

- **背景 / 关联问题**：
- **核心改动**：

## 变更类型

- [ ] `feat` 新功能
- [ ] `fix` 缺陷修复
- [ ] `chore` 工程配置 / CI / 依赖 / Skill / 发版准备
- [ ] `docs` 文档 / GitHub Pages（`site/`）

## 跨平台影响与风险

- **受影响平台**：macOS / Windows / Linux（请说明实际验证过的平台）
- **数据与配置兼容**：是否影响 `~/.kitbar/` 或 `%LOCALAPPDATA%\Kitbar\` 现有数据、配置或进程托管
- **回滚方案**：

## 性能与资源影响

无，原因：

## 效果验证

<!-- UI 或交互变更请附修改前后截图/录屏；纯底层/配置改动可填写 `N/A` 并简述原因 -->

## 三端验证与门禁自检

- [ ] 从最新 `main` 切出的短生命周期分支提交，未直推 `main`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` 通过
- [ ] `cargo check --workspace` 通过
- [ ] `cargo test --workspace` 通过
- [ ] `pnpm --filter @kitbar/desktop typecheck && pnpm --filter @kitbar/desktop build` 通过
- [ ] 改动涉及 `#[cfg(windows)]` / `windows-sys` 时已核对符号的 `#[cfg(feature = "...")]` 门控、大小写兼容与 Unix 专用导入隔离
- [ ] 改动涉及 `.github/workflows/` 时已设置最小权限、`timeout-minutes` 与 `persist-credentials: false`，可选 Secret 未通过 `env:` 空字符串透传
- [ ] 未提交硬编码个人路径（`/Users/<user>/...` 或 `C:\Users\<user>\...`）及临时产物
