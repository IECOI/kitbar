# 安全策略（Security Policy）

感谢你关注 **Kitbar** 的安全性。

## 安全边界说明

Kitbar 在设计与分发中默认遵循以下安全边界：

- **产物完整性校验**：同步团队 Registry 归档时强制校验 SHA256，并在解压阶段拦截路径穿越（Zip Slip）。
- **客户端自动更新签名**：正式发布版使用 Ed25519 公私钥校验 `latest.json` 与更新包签名，未配置签名密钥的 CI 会直接失败退出。
- **本地隔离与 IPC 安全**：仅读写隔离目录（macOS/Linux `~/.kitbar/`，Windows `%LOCALAPPDATA%\Kitbar\`），本地 IPC 使用 Unix Domain Socket（权限 `0600`，目录 `0700`）或 Windows Named Pipe，不暴露本地 TCP 控制端口。
- **CI 最小权限**：GitHub Actions 工作流默认 `contents: read`，检出代码默认 `persist-credentials: false`，仅在发布与写缓存等必要 job 上局部提权。

## 私密漏洞报告

如果你发现了安全漏洞（例如签名绕过、路径穿越、本地提权或供应链风险），**请不要直接提交公开 Issue 或 PR**。

请通过 GitHub Security Advisories 私密提交报告：
https://github.com/IECOI/kitbar/security/advisories/new

报告中建议包含：

1. 受影响的 Kitbar 版本与操作系统 / 架构；
2. 复现步骤或最小 PoC；
3. 潜在影响范围与修复建议（如有）。
