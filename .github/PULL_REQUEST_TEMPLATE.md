## 变更说明

- **背景 / 关联问题**：
- **核心改动**：

## 变更类型

- [ ] `feat` 新功能
- [ ] `fix` 缺陷修复
- [ ] `chore` 工程配置 / CI / 依赖 / Skill / 发版准备
- [ ] `docs` 文档 / GitHub Pages（`site/`）

## 三端验证与门禁自检

- [ ] 从最新 `main` 切出的短生命周期分支提交，未直推 `main`
- [ ] `cargo check --workspace` 通过
- [ ] `cargo test --workspace` 通过
- [ ] `pnpm --filter @kitbar/desktop typecheck && pnpm --filter @kitbar/desktop build` 通过
- [ ] 改动涉及 `#[cfg(windows)]` / `windows-sys` 时已核对符号的 `#[cfg(feature = "...")]` 门控与 Unix 专用导入隔离
- [ ] 改动涉及 `.github/workflows/` 时，可选 Secret 未直接通过 `env:` 空字符串透传
- [ ] 未提交硬编码个人路径（`/Users/<user>/...` 或 `C:\Users\<user>\...`）及临时产物
