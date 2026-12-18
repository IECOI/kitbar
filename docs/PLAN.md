# Kitbar：跨平台团队内研系统统一管理工具规划

## 1. 项目概述与背景

在团队内部协同研发过程中，成员（包括后端、前端、测试、产品及跨组协作者）经常需要共同使用多套内部系统，但普遍面临以下四类高频痛点：

1. **版本碎片化**：团队成员本地运行的内部服务与 CLI 工具版本不一致，容易导致协议/接口不兼容、问题难以复现，版本升级往往依赖人工群消息通知。
2. **环境与初始化复杂**：新人入职、换机或切换分支环境时，需要手工配置特定版本的运行时、环境变量、内部证书与初始化脚本，且 macOS / Windows / Linux 平台差异大。
3. **进程与状态黑盒**：本地守护进程/服务是否健康运行、占用了哪个端口、日志在哪里输出均不透明；退出应用后残留僵尸进程更是常导致升级时文件被锁死（典型如 Windows 下覆盖失败或端口占用）。
4. **非研发成员无 Git 权限**：团队并非所有协作者都拥有内部业务源码仓的 Git 访问权限，工具分发与更新绝不能依赖本地 `git clone`、SSH Key 或本地源码编译。

### 产品定位（参考 QoderWake，只保留 Toolbar）

- **打开即就绪**：双击启动 `Kitbar` 后，应用静默连接或拉起核心守护进程 `kitbard`，自动完成团队环境自检、隔离运行时准备、初始化钩子执行及必选常驻服务的拓扑拉起。
- **纯 Toolbar 极简体验**：**不设厚重主窗口，不在 macOS Dock / Windows & Linux 任务栏常驻占坑**。macOS 仅常驻顶部菜单栏图标，Windows / Linux 仅常驻系统托盘图标，点击呼出紧凑的轻量 Popover 面板即可完成全盘管控。
- **三态统一底座**：基于同一份声明式清单协议，统一纳管 **本地常驻服务/网关（`daemon`）**、**团队自研工具链（`cli`）** 与 **共享研发底座/环境配置（`runtime` / `env`）**。

---

## 2. 已确认的核心设计决策

| 决策维度 | 最终确认方案 | 设计考量与补充说明 |
| :--- | :--- | :--- |
| **产品与工程命名** | **Kitbar**（应用 `Kitbar` · 守护进程 `kitbard` · 命令行 `kitbar` · 数据目录 `~/.kitbar` / `%LOCALAPPDATA%\Kitbar`） | 避开与 JetBrains Toolbox 重名，语义直观贴合“纯工具栏集成团队套件”。 |
| **技术栈选型** | **Tauri v2**（Rust 核心与守护进程 + React / TypeScript / Tailwind CSS 托盘 Popover） | 常驻内存低、二进制包体小、原生系统托盘与跨平台系统 API（进程组 / Win32 Job Object）能力强。 |
| **目标平台范围** | **macOS（arm64 / x64）+ Windows（x64）+ Linux（含系统托盘 AppIndicator）** 全三端支持 | 架构层一次性覆盖三端托盘窗口定位、IPC 传输、进程树回收与路径规范。 |
| **UI 与视觉风格** | **简体中文 + 固定浅色**，360px 紧凑 Popover | 贴合原生桌面工具栏质感；系统列表、详情日志、环境自检（Doctor）、偏好设置全部在 Popover 内切换。 |
| **退出与守护策略** | 隐藏弹窗时守护进程与服务持续运行；点击「退出 Kitbar」**默认优雅回收全部托管子进程树并退出 `kitbard`** | 防止端口残留和文件锁死；同时在设置中提供「退出界面时保持后台服务运行」（`keep_daemon_on_quit = false`，默认关闭）高级开关。 |
| **三大托管形态** | 1. **`daemon`**：本地常驻服务 / Web 控制台 / 代理网关（Go / Node / Python）<br>2. **`cli`**：团队自研 CLI 工具链（版本隔离 + `~/.kitbar/bin/` 统一 Shim 与 PATH 注入）<br>3. **`runtime` / `env`**：研发底座与统一配置（便携运行时、团队 `shared_env`、内部证书与幂等 `bootstrap`） | 一期清单协议与示例沙箱即完整覆盖三类形态。 |
| **分发与权限模型** | **Artifact-First HTTP Registry**（`catalog.json` + `manifest.json` + 预编译归档 + SHA256），**全员免 Git 权限** | 支持断网本地缓存降级、离线包导入，以及面向有源码权限研发人员的本地 `dev_override`。 |

---

## 3. 总体系统架构

### 3.1 分层拓扑与数据流

```mermaid
flowchart TB
    subgraph Remote["团队分发源（免 Git 权限）"]
        CI["CI/CD 构建流水线\n(各业务源码仓)"] -->|发布预编译产物 + SHA256 + 签名| REG["HTTP / OSS Registry\ncatalog.json + bundles"]
    end

    subgraph Local["用户本机（macOS / Windows / Linux）"]
        TRAY["Tauri v2 纯托盘壳 (kitbar-app)\n菜单栏/托盘图标 + 360px Popover UI"]
        CLI["kitbar CLI (终端辅助入口)"]
        DAEMON["Rust 核心守护进程 (kitbard)\n单实例锁 · Registry同步 · 环境引擎 · 进程托管"]

        subgraph Managed["隔离托管区 (~/.kitbar 或 %LOCALAPPDATA%\\Kitbar)"]
            RT["便携运行时与底座 (runtime/env)\nNode / Python / uv / 内部证书 / shared_env"]
            SYS1["内研系统 A (daemon)\nreleases/v1.4.2 + current 指针"]
            SYS2["内研系统 B (Web Service / Gateway)\n健康探针 + 按大小轮转日志"]
            SYS3["内研系统 C (cli)\n~/.kitbar/bin/ 统一 Shim 入口"]
        end
    end

    REG -->|HTTPS 拉取清单 & 断点下载| DAEMON
    TRAY <-->|"Unix Socket / Windows Named Pipe\n(JSON-RPC 2.0 + 状态事件流)"| DAEMON
    CLI <-->|"本地 IPC"| DAEMON
    DAEMON -->|进程组/JobObject 托管| SYS1
    DAEMON -->|进程组/JobObject 托管| SYS2
    DAEMON -->|原子切换版本指针 & Shim| SYS3
    DAEMON -->|静默准备与环境变量注入| RT
```

### 3.2 双进程分离与跨平台本地 IPC

Kitbar 刻意将 **UI 表现层 (`kitbar-app`)** 与 **控制/托管平面 (`kitbard`)** 拆分为两个独立进程：

- **纯前端极低开销**：`kitbar-app` 平时可隐藏 Popover WebView，日常常驻主要由纯 Rust 编写的 `kitbard` 维持（内存占用通常约 10–20MB）。
- **故障边界隔离**：WebView 渲染异常或重载不会影响后台已经跑起来的网关、数据库代理或 MCP/Web 服务。
- **零 TCP 端口占用的本地 IPC**：
  - **macOS / Linux**：使用 Unix Domain Socket，固定路径 `~/.kitbar/run/kitbard.sock`（权限 `0600`）。
  - **Windows**：使用 Named Pipe，固定路径 `\\.\pipe\kitbard`（仅限当前用户 SID 访问）。
- **通信协议**：采用换行分隔的 **JSON-RPC 2.0（NDJSON）**，同一连接或双通道同时支持：
  - **Request / Response**：前端或 `kitbar` CLI 下发 `get_snapshot`、`sync_catalog`、`start_system`、`stop_system`、`restart_system`、`upgrade_system`、`rollback_system`、`run_doctor`、`read_logs`、`shutdown_daemon` 等指令。
  - **Server Push Events**：`kitbard` 主动向已连接的托盘外壳推送 `snapshot_updated`、`bootstrap_progress`、`download_progress`、`health_changed`、`log_line` 事件，确保状态灯与界面实时同步。

---

## 4. 无 Git 权限的分发与鉴权体系

为了彻底消除「并非所有团队成员都有 Git 权限」这一硬约束，Kitbar 采用 **源码与分发完全解耦（Artifact-First）** 的架构：

### 4.1 发布侧与消费侧解耦
- **发布侧（仅研发与 CI 接触 Git）**：业务仓库发布 Tag 时，由 CI 流水线负责交叉编译或打包产出对应平台归档（`darwin-arm64`、`darwin-x64`、`windows-x64`、`linux-x64`），计算 `sha256`（及可选 Ed25519 签名），生成该版本的 `manifest.json`，上传到内网静态 HTTP 服务器或对象存储（OSS / S3 / MinIO / 内网 Nginx），并更新通道索引 `catalog.json`。
- **消费侧（全员零 Git 依赖）**：测试、产品、运营、跨团队协作者及研发本机均只需一个可访问 Registry 的 HTTPS 地址即可完成全套系统的发现、安装、启动与升级，无需安装 Git、无需配置 SSH Key、无需本地编译环境。

### 4.2 渐进式鉴权模型（L0 → L1 → L2）
- **L0（Phase 1 MVP 默认）**：公司内网 / VPN 直连的只读 HTTPS Registry（或内网静态网关），零登录摩擦，打开即同步。
- **L1（Phase 2 团队接入码 / 静态 Token）**：首次启动时输入团队一次性接入码（Join Code）或配置 Bearer Token，通过系统原生密钥链安全持久化（macOS Keychain / Windows Credential Manager / Linux Secret Service），所有下载请求自动附加鉴权头。
- **L2（Phase 2/3 企业 SSO）**：对接飞书 / OIDC 授权登录，根据成员所属部门与角色动态返回允许安装的 `catalog.json` 子集。

### 4.3 断网降级与研发本地覆盖（Dev Override）
- **断网缓存降级**：每次成功拉取 `catalog.json` 与 `manifest.json` 后会原子落盘至 `~/.kitbar/cache/registry/`；当团队成员处于离线、VPN 未连或 Registry 临时不可达时，引擎自动回退读取本地缓存清单，所有已安装的 `daemon` 服务与 `cli` 工具仍可正常启停使用，并在顶栏给出轻提示。
- **离线包兜底导入**：支持导入 `.kitpkg.tar.gz` / `.zip` 离线归档包用于内网隔离环境。
- **开发者本地覆盖（Dev Override）**：仅面向拥有源码并需要本地联调的研发人员——允许在 `~/.kitbar/config.toml` 中为指定系统开启本地覆盖：
  ```toml
  [dev_override.im-local-gateway]
  enabled = true
  work_dir = "<path-to-local-repo>/gateway"
  command = "./target/debug/gateway"
  args = ["serve", "--port", "18080"]
  ```
  托盘卡片会显示醒目的 `DEV` 徽标，提醒当前运行的是本地开发版而非团队 Registry 锁定版本。

---

## 5. 统一声明式清单协议（Catalog & System Manifest）

团队内任意系统只需按规范发布两类 JSON 清单，即可被 Kitbar 统一纳管。

### 5.1 团队通道清单：`catalog.json`

```json
{
  "schema_version": "1",
  "team": "IM-Engineering",
  "channel": "stable",
  "updated_at": "2026-12-18T10:00:00Z",
  "shared_env": {
    "TEAM_ENV": "dev",
    "TEAM_REGION": "cn-hangzhou",
    "NO_PROXY": "localhost,127.0.0.1,.internal"
  },
  "systems": [
    {
      "id": "team-base-env",
      "name": "IM 研发基础底座",
      "description": "统一 Node/Python 便携运行时与内网根证书",
      "kind": "runtime",
      "latest_version": "1.0.0",
      "min_supported_version": "1.0.0",
      "auto_start": true,
      "required": true,
      "manifest_url": "https://registry.internal/systems/team-base-env/1.0.0/manifest.json"
    },
    {
      "id": "im-local-gateway",
      "name": "IM 本地联调网关",
      "description": "统一 API 代理、鉴权转发与本地 Web 控制台",
      "kind": "daemon",
      "latest_version": "1.4.2",
      "min_supported_version": "1.3.0",
      "auto_start": true,
      "depends_on": ["team-base-env"],
      "manifest_url": "https://registry.internal/systems/im-local-gateway/1.4.2/manifest.json"
    },
    {
      "id": "im-cli",
      "name": "IM 研发工具集 CLI",
      "description": "全员统一脚本、联调发包与诊断命令行",
      "kind": "cli",
      "latest_version": "2.1.0",
      "min_supported_version": "2.0.0",
      "auto_start": false,
      "depends_on": ["team-base-env"],
      "manifest_url": "https://registry.internal/systems/im-cli/2.1.0/manifest.json"
    }
  ]
}
```

### 5.2 三类形态的 `manifest.json` 完整示例

#### (1) `kind: "daemon"` — 本地常驻服务 / Web 控制台 / 代理网关

```json
{
  "schema_version": "1",
  "id": "im-local-gateway",
  "version": "1.4.2",
  "kind": "daemon",
  "artifacts": {
    "darwin-arm64": {
      "url": "https://registry.internal/artifacts/im-local-gateway/1.4.2/gateway-darwin-arm64.tar.gz",
      "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    },
    "darwin-x64": {
      "url": "https://registry.internal/artifacts/im-local-gateway/1.4.2/gateway-darwin-x64.tar.gz",
      "sha256": "..."
    },
    "windows-x64": {
      "url": "https://registry.internal/artifacts/im-local-gateway/1.4.2/gateway-windows-x64.zip",
      "sha256": "..."
    },
    "linux-x64": {
      "url": "https://registry.internal/artifacts/im-local-gateway/1.4.2/gateway-linux-x64.tar.gz",
      "sha256": "..."
    }
  },
  "requires": [
    { "system_id": "team-base-env", "min_version": "1.0.0" }
  ],
  "env": {
    "GATEWAY_DATA_DIR": "${KITBAR_DATA_DIR}",
    "GATEWAY_PORT": "18080"
  },
  "bootstrap": [
    {
      "id": "init-default-config",
      "command": "./bin/gateway",
      "args": ["init", "--data-dir", "${KITBAR_DATA_DIR}", "--if-missing"],
      "run_once_per_version": false
    }
  ],
  "service": {
    "command": "./bin/gateway",
    "args": ["serve", "--port", "18080"],
    "ports": [18080],
    "graceful_shutdown_ms": 5000,
    "restart_policy": {
      "enabled": true,
      "max_retries": 5,
      "initial_backoff_ms": 1000,
      "max_backoff_ms": 15000
    },
    "healthcheck": {
      "type": "http",
      "url": "http://127.0.0.1:18080/healthz",
      "interval_ms": 5000,
      "timeout_ms": 2000,
      "failure_threshold": 3
    }
  },
  "actions": [
    {
      "id": "open-console",
      "label": "打开控制台",
      "type": "open_url",
      "target": "http://127.0.0.1:18080"
    }
  ]
}
```

#### (2) `kind: "cli"` — 团队自研 CLI 工具链

```json
{
  "schema_version": "1",
  "id": "im-cli",
  "version": "2.1.0",
  "kind": "cli",
  "artifacts": {
    "darwin-arm64": { "url": "https://registry.internal/artifacts/im-cli/2.1.0/im-cli-darwin-arm64.tar.gz", "sha256": "..." },
    "windows-x64": { "url": "https://registry.internal/artifacts/im-cli/2.1.0/im-cli-windows-x64.zip", "sha256": "..." },
    "linux-x64": { "url": "https://registry.internal/artifacts/im-cli/2.1.0/im-cli-linux-x64.tar.gz", "sha256": "..." }
  },
  "shims": [
    {
      "name": "im",
      "target": "./bin/im-cli",
      "default_args": []
    }
  ],
  "bootstrap": [
    {
      "id": "verify-cli",
      "command": "./bin/im-cli",
      "args": ["--version"],
      "run_once_per_version": true
    }
  ],
  "actions": [
    {
      "id": "copy-cmd",
      "label": "复制示例命令",
      "type": "copy_text",
      "target": "im doctor"
    }
  ]
}
```

#### (3) `kind: "runtime"` — 研发底座与统一配置（运行时 / 环境变量 / 内部证书）

```json
{
  "schema_version": "1",
  "id": "team-base-env",
  "version": "1.0.0",
  "kind": "runtime",
  "artifacts": {
    "darwin-arm64": { "url": "https://registry.internal/artifacts/base-env/1.0.0/base-env-darwin-arm64.tar.gz", "sha256": "..." },
    "windows-x64": { "url": "https://registry.internal/artifacts/base-env/1.0.0/base-env-windows-x64.zip", "sha256": "..." },
    "linux-x64": { "url": "https://registry.internal/artifacts/base-env/1.0.0/base-env-linux-x64.tar.gz", "sha256": "..." }
  },
  "env_exports": {
    "NODE_EXTRA_CA_CERTS": "${KITBAR_SYSTEM_CURRENT}/certs/team-internal-ca.pem",
    "TEAM_RUNTIME_ROOT": "${KITBAR_SYSTEM_CURRENT}"
  },
  "path_exports": [
    "./node/bin",
    "./uv"
  ],
  "bootstrap": [
    {
      "id": "sync-team-gitconfig",
      "command": "./scripts/apply-env",
      "args": ["--data-dir", "${KITBAR_DATA_DIR}"],
      "run_once_per_version": false
    }
  ]
}
```

---

## 6. 隔离式本地目录、原子升级与防残留进程托管

### 6.1 隔离式本地目录规范

彻底不污染系统全局目录（如 `/usr/local/bin` 或系统级 Python/Node），所有文件集中收纳在隔离根目录中：
- **macOS / Linux**：`~/.kitbar/`
- **Windows**：`%LOCALAPPDATA%\Kitbar\`

```text
~/.kitbar/
├── config.toml                    # 用户配置（Registry URL、通道、退出策略、Dev Override）
├── state.json                     # 已安装版本、服务启停偏好、最近同步元数据
├── run/
│   ├── kitbard.lock               # 单实例排他文件锁（防止双开守护进程）
│   └── kitbard.sock               # Unix Domain Socket（Windows 为 \\.\pipe\kitbard）
├── bin/                           # 唯一推荐注入用户 PATH 的目录，存放各 CLI 的统一 Shim
├── runtimes/                      # 由 runtime 类清单管理的隔离便携运行时或共享资产
├── systems/
│   └── <system-id>/
│       ├── releases/
│       │   ├── 1.4.1/             # 不可变版本目录（支持秒级回滚）
│       │   └── 1.4.2/             # 新版本先下载解压到独立目录，零文件锁冲突
│       ├── current                # 原子切换指针（Unix 软链 / Windows Junction 或版本指针文件）
│       ├── data/                  # 持久化工作数据（跨版本升级完整保留）
│       └── logs/                  # stdout / stderr 按大小自动轮转的日志文件（默认单文件 5MB × 3 份）
└── cache/
    ├── registry/                  # 离线缓存的 catalog.json 与 manifest.json
    └── downloads/                 # 分块下载暂存与 SHA256 校验区
```

### 6.2 不可变槽位与防占用原子升级

针对 Windows/macOS 常见的“旧进程占用二进制文件导致覆盖升级失败”痛点，Kitbar 严格执行 **先下后切、停旧起新** 五步事务：

1. **并行预下载与校验**：在旧版本服务保持正常运行期间，下载新版本归档包至 `cache/downloads/`，校验 `SHA256`（及 Phase 2 的 Ed25519 签名）。
2. **独立目录解压**：解压到全新的 `releases/<new_version>/`，不触碰正在被占用的 `releases/<old_version>/`。
3. **停止旧进程树**：若目标为 `daemon` 且正在运行，按 OS 级进程树机制发送优雅关闭信号并等待端口彻底释放。
4. **原子切换 `current` 指针**：更新 `current` 指向新版本（同时重建 `cli` 在 `~/.kitbar/bin/` 下的 Shim）。
5. **拉起与健康回滚保护**：执行新版本 `bootstrap` 并拉起服务；若新版本在启动窗口内连续健康检查失败，支持**一键回滚**切换回上一已保留版本。

### 6.3 跨平台 OS 级进程树回收（零僵尸进程）

为保证“停止服务”、“热升级”或“退出 Kitbar”时绝不遗留孤儿/孙子进程：

- **macOS / Linux**：
  - 拉起服务时通过 `CommandExt::process_group(0)` 为每个托管系统建立独立进程组（`PGID = child_pid`）。
  - 停止时向 `-PGID` 发送 `SIGTERM`，等待 `graceful_shutdown_ms`（默认 5000ms），若进程组仍未完全退出则发送 `SIGKILL` 强制清场。
- **Windows**：
  - 为每个托管服务创建一个独立的 Win32 **Job Object**，并设置 `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`。
  - 通过 `AssignProcessToJobObject` 绑定主进程及所有派生子进程；一旦关闭 Job 句柄或 `kitbard` 异常退出，Windows 内核自动清理整棵进程树。

### 6.4 启动即就绪编排流水线（Preflight Pipeline）

```text
启动 Kitbar 应用
  ├── 1. 托盘初始化：隐藏 Dock / 任务栏，注册三端系统托盘（初始状态：蓝灯·准备中）
  ├── 2. 守护进程握手：检测 kitbard IPC；未存活则以 detached 模式拉起内置 Sidecar kitbard
  ├── 3. 单实例校验：kitbard 持有 ~/.kitbar/run/kitbard.lock
  ├── 4. 同步团队清单：拉取 Registry catalog.json（失败自动回退本地缓存并标注离线状态）
  ├── 5. 环境底座就绪：优先安装/校验 kind="runtime" 系统，注入 shared_env 与 PATH Shim
  ├── 6. 必选系统补齐：拉取缺失的 required=true / auto_start=true 系统，执行幂等 bootstrap
  ├── 7. 拓扑拉起与探针：按 depends_on 拓扑顺序拉起 daemon 服务，开启 HTTP/TCP 健康检查
  └── 8. 就绪反馈：通过 IPC 推送最新快照，托盘状态灯切换为绿灯（全部就绪）
```

---

## 7. 纯 Toolbar 极简 UI 与交互规范

![Kitbar UI 概念图](./assets/kitbar-ui-concept.jpg)

### 7.1 三端系统托盘兼容行为

| 平台 | 窗口隐藏与常驻形态 | 图标与菜单交互规范 |
| :--- | :--- | :--- |
| **macOS** | 设置 `ActivationPolicy::Accessory`，不在 Dock 与 `Cmd+Tab` 出现，关闭弹窗仅隐藏不退出 | 顶部菜单栏单色模板图标 + 状态圆点；左键点击贴靠菜单栏图标弹出 Popover；失焦自动隐藏（开启 Pin 时保持固定） |
| **Windows** | 主窗口设置 `skip_taskbar(true)` 且不显示在 `Alt+Tab` | 右下角系统托盘图标；左键弹出贴靠任务栏上方的 Popover；右键弹出原生极简菜单（立即同步 / 打开日志目录 / 开机自启 / 退出并停止全部服务） |
| **Linux** | 主窗口设置 `skip_taskbar(true)`，使用 `libayatana-appindicator3` / `libappindicator3` 渲染托盘 | 左键单击/激活弹出 Popover（因不同桌面环境对托盘图标几何坐标支持差异，提供安全兜底定位至屏幕右上角/光标附近）；右键菜单同步提供全部快捷入口 |

### 7.2 托盘状态灯四态语义
- **绿灯（全部就绪）**：所有应运行的 `daemon` 均处于健康状态，无严重错误。
- **蓝灯（初始化 / 同步 / 升级中）**：正在执行 Preflight 就绪检查、下载安装包或切换版本。
- **黄灯（有可用更新 / 离线降级 / 非必选未启动）**：存在新版本待升级、Registry 离线使用缓存，或低于 `min_supported_version`。
- **红灯（异常告警）**：必选系统启动失败、端口冲突无法启动、或健康检查连续失败。

### 7.3 360px 固定浅色中文 Popover 四视图结构

Popover 默认尺寸 **`360px × 480px`**（固定浅色主题，视觉参考概念图，失焦自动收起，支持顶部图钉 `Pin` 按钮固定），所有操作在弹窗内平滑切换，不弹厚重二级大窗口：

1. **主面板（系统列表视图）**
   - **顶栏**：团队名称与通道标签（如 `IM-Engineering · Stable`）、全局健康状态点、立即同步按钮、图钉固定按钮、设置齿轮按钮。
   - **就绪进度条 / 更新公告条（按需出现）**：首次打开准备环境时内联展示 `正在准备团队环境 (3/4)`；有系统存在新版本时显示轻量提示条（标明“无需 Git · 已从团队 Registry 同步”）。
   - **系统卡片区**：按分类或优先级展示受管系统，每张卡片展示：
     - 状态指示灯（运行中 / 启动中 / 已停止 / 异常 / 更新中）
     - 系统名称 + 当前版本号（若有更新，右侧直接呈现蓝色胶囊按钮 `升级 v1.4.2`；低于最低兼容版本时显示警示标识）
     - 辅助元信息：`daemon` 显示端口与运行时长；`cli` 显示 `已注入 PATH` 与命令名；`runtime` 显示已加载环境变量数
     - 紧凑操作栏：`启动/停止`、`重启`、`打开控制台`（或复制 CLI 命令）、点击卡片进入详情。
   - **底栏**：环境自检快捷入口（`环境体检: 正常`）· `日志目录` · `退出 Kitbar`。
2. **系统详情与实时日志视图**
   - 顶部返回箭头 + 版本切换/一键回滚按钮（显示已缓存历史版本列表）。
   - 2×2 紧凑遥测栅格：健康探针状态（`健康 200 OK`）、`PID`、监听端口、运行时长（`runtime`/`cli` 则展示本地路径与注入变量）。
   - 内嵌深色等宽实时日志框（默认展示最近 200 行 stdout/stderr，支持一键复制与打开完整日志文件）。
   - 底部操作条：`打开 Web 控制台`、`重启服务`、`停止服务`。
3. **环境自检（Environment Doctor）视图**
   - 顶部 `环境体检` 标题与 `一键修复` 按钮。
   - 分项检查清单：
     - 守护进程 `kitbard` IPC 连通性
     - 团队 HTTP Registry 连通性与缓存状态（免 Git）
     - `~/.kitbar/bin` 是否已加入当前 Shell PATH（提供一键写入 `~/.zshrc` / `~/.bashrc` / Windows 用户环境变量 PATH 的修复动作）
     - 共享 `runtime` 与证书就绪状态
     - 托管服务声明端口冲突检查（检测被谁占用并给出处理建议）
4. **偏好设置视图**
   - 团队 Registry 地址配置与连通性测试、通道切换（`stable` / `beta`）。
   - 开机自启动开关（Launch at Login）。
   - 退出行为开关：「退出 Kitbar 时保持后台服务继续运行」（默认关闭，即默认彻底停止所有服务防残留）。
   - 开发者模式快捷入口（打开 `~/.kitbar/config.toml` 或查看本地数据目录 `~/.kitbar/`）。

---

## 8. 分阶段路线图与 Phase 1（MVP）详细工程规划

### 8.1 三阶段路线图

| 阶段 | 核心目标 | 核心交付物 |
| :--- | :--- | :--- |
| **Phase 1：MVP 闭环（规划确认后立即启动）** | 跑通「打开即就绪 → 三端纯托盘管理 → 守护进程托管 → 无 Git 一键升级与回滚」全链路 | Rust + Tauri v2 Monorepo 骨架、`kitbar-protocol`、`kitbar-core`、`kitbard`、`kitbar-cli`、Tauri v2 纯托盘中文浅色应用、本地 Mock HTTP Registry + 覆盖 `daemon`/`cli`/`runtime` 三态的示例系统 |
| **Phase 2：企业内网与生产治理** | 对接真实内网基础设施与安全校验 | 团队接入码 / Bearer Token + OS Keyring 存储、企业 SSO（飞书/OIDC）、Ed25519 产物数字签名校验、便携运行时（Node/uv/Python）内置下载模板、Doctor 一键自动修复 PATH 与证书 |
| **Phase 3：全员分发与规模化运维** | 全员零门槛分发安装与线上排障闭环 | Tauri 应用自动更新器（`tauri-plugin-updater`）、强制最低版本阻断策略、一键导出脱敏诊断包（日志+环境快照）、CI 自动化构建 macOS 公证 DMG / Windows NSIS / Linux AppImage & Deb |

### 8.2 Phase 1（MVP）拟建 Monorepo 工程结构

规划批准后，将在仓库根目录按依赖自底向上搭建以下目录：

```text
<repo-root>/
├── Cargo.toml                         # Rust Workspace（统一共享依赖版本）
├── package.json                       # 根脚本（mock-registry / dev:desktop / check）
├── pnpm-workspace.yaml                # pnpm Workspace 配置
├── docs/
│   ├── PLAN.md                        # 本规划文档
│   └── assets/kitbar-ui-concept.jpg   # UI 概念图
├── crates/
│   ├── kitbar-protocol/               # [Crate 1] 协议与数据契约层（零 IO）
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── manifest.rs            # TeamCatalog / SystemManifest / Artifact / Service / Shim / SemVer 校验
│   │       └── ipc.rs                 # JSON-RPC 2.0 请求/响应、DaemonSnapshot、BootstrapProgress、LogLine 事件
│   ├── kitbar-core/                   # [Crate 2] 核心业务与跨平台托管引擎
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── config.rs              # config.toml & state.json 读写、DevOverride 配置
│   │       ├── paths.rs               # 跨平台 ~/.kitbar 与 %LOCALAPPDATA%\Kitbar 目录规范
│   │       ├── registry.rs            # 无 Git HTTP Registry 客户端、离线缓存、流式下载、SHA256 校验、tar.gz/zip 解压
│   │       ├── slots.rs               # 不可变 releases/ 安装、原子 current 指针切换、Shim 生成、一键回滚
│   │       ├── supervisor.rs          # 跨平台进程树托管（Unix process_group+killpg / Windows Job Object）、重启退避、HTTP/TCP 健康探针、轮转日志
│   │       ├── doctor.rs              # IPC/Registry/PATH/Runtime/端口占用 体检项与修复建议
│   │       └── engine.rs              # KitbarEngine：Preflight 就绪编排、拓扑启停、升级回滚事务与事件广播
│   ├── kitbard/                       # [Crate 3] 无头守护进程二进制
│   │   ├── Cargo.toml
│   │   └── src/
│   │       ├── main.rs                # 单实例锁、信号监听、启动 Preflight 流水线
│   │       └── ipc_server.rs          # 跨平台 UDS (macOS/Linux) + Named Pipe (Windows) JSON-RPC 服务端
│   └── kitbar-cli/                    # [Crate 4] 终端 CLI 辅助工具
│       ├── Cargo.toml
│       └── src/
│           └── main.rs                # status / sync / start / stop / restart / upgrade / rollback / doctor / logs
├── apps/
│   └── desktop/                       # [Tauri v2] 纯 Toolbar 三端桌面壳 + React UI
│       ├── package.json
│       ├── index.html
│       ├── tsconfig.json
│       ├── tailwind.config.ts
│       ├── src/                       # React + TypeScript + Tailwind 浅色中文 360px Popover
│       │   ├── App.tsx                # 视图路由与 Tauri IPC 事件订阅
│       │   ├── lib/api.ts             # invoke 封装与强类型状态定义
│       │   └── components/
│       │       ├── HeaderBar.tsx      # 团队通道标识 + 状态点 + 同步/Pin/设置按钮
│       │       ├── BootstrapBanner.tsx# 打开即就绪进度条与更新提示条
│       │       ├── SystemCard.tsx     # daemon / cli / runtime 统一紧凑卡片
│       │       ├── SystemDetailView.tsx # 详情遥测 + 版本回滚 + 实时日志框
│       │       ├── DoctorView.tsx     # 环境自检与一键修复界面
│       │       └── SettingsView.tsx   # Registry / 通道 / 开机自启 / 退出守护策略
│       └── src-tauri/
│           ├── Cargo.toml
│           ├── tauri.conf.json        # 无边框 Popover 窗口（visible: false, skipTaskbar: true, 360x480）
│           ├── capabilities/default.json
│           └── src/
│               ├── main.rs
│               ├── lib.rs             # macOS Accessory 模式、单实例校验、Sidecar kitbard 生命周期托管
│               ├── tray.rs            # 三端托盘图标、四态图标切换、Popover 贴靠定位与失焦收起、右键菜单
│               └── ipc_client.rs      # 连接 kitbard 本地 IPC 的异步桥接与 Tauri Commands
└── examples/
    └── mock-registry/                 # 零外部依赖端到端联调沙箱
        ├── serve.mjs                  # 一键构建示例归档包、计算 SHA256 并启动本地静态 HTTP Registry
        ├── toggle-version.mjs         # 一键在 v1.0.0 与 v1.1.0 之间切换发布通道，模拟团队发版
        └── fixtures/
            ├── demo-gateway/          # Node/HTTP 常驻服务示例（含 /healthz 与内置简明 Web 控制台）
            ├── demo-cli/              # 自研 CLI 工具示例（自动安装到 ~/.kitbar/bin/demo-cli）
            └── demo-env/              # 研发底座与统一环境变量/证书配置示例
```

---

## 9. 验证计划

### 9.1 自动化测试验证（Phase 1 完成后运行）

1. **Rust Workspace 全量编译与单测**：
   ```bash
   cargo test --workspace
   ```
   重点验证：
   - `kitbar-protocol`：Catalog / Manifest 解析、缺失字段校验、SemVer 版本对比及低版本告警判定。
   - `kitbar-core`：SHA256 校验拦截损坏包、不可变槽位切换与回滚保留 `data/`、跨平台进程树启动/健康检查/强制终止（校验子进程与孙进程均彻底退出）、离线缓存降级读取。
2. **前端类型与打包检查**：
   ```bash
   pnpm --filter @kitbar/desktop typecheck
   pnpm --filter @kitbar/desktop build
   ```
3. **Tauri 桌面应用编译检查**：
   ```bash
   cargo check --workspace
   ```

### 9.2 端到端手动验收清单

1. **无 Git 环境启动即就绪**：
   - 运行 `examples/mock-registry` 启动本地静态 HTTP Registry。
   - 启动 `Kitbar` 桌面应用，确认 macOS Dock 无图标（Windows/Linux 任务栏无窗口），顶部菜单栏/托盘出现状态图标。
   - 点击图标弹出 360px 浅色中文 Popover，确认无需任何 Git 操作即自动完成 `demo-env`（环境底座）、`demo-gateway v1.0.0`（常驻服务）与 `demo-cli`（CLI 工具）的安装与启动，状态灯转为绿色，点击「打开控制台」可访问本地 Web 页面，终端通过 `~/.kitbar/bin/demo-cli` 可直接执行命令。
2. **热升级防占用与一键回滚**：
   - 使用脚本将 Mock Registry 中的 `demo-gateway` 推高至 `v1.1.0`，在面板点击同步。
   - 确认卡片出现 `升级 v1.1.0` 按钮；点击后观察旧进程优雅释放端口、原子切换至 `v1.1.0` 并重新通过健康检查（控制台页面显示版本号变为 `v1.1.0`）。
   - 进入详情页点击「回滚」，确认瞬间切回 `v1.0.0` 且持久化目录 `data/` 未丢失。
3. **断网缓存降级**：
   - 停止 Mock Registry 模拟断网后重启 Kitbar，确认顶部轻提示离线状态，但已安装的 `demo-gateway` 依然自动拉起并正常工作。
4. **无残留彻底退出**：
   - 点击底栏「退出 Kitbar」（或托盘右键「退出并停止所有服务」），随后通过 `ps aux | grep kitbar`、`ps aux | grep demo-gateway` 与端口检查工具确认 `kitbard` 与全部托管进程树均已彻底回收。
5. **Linux / Windows 构建兼容性提示**：
   - Linux 打包与运行需系统安装 `libayatana-appindicator3-dev`（或 `libappindicator3-dev`）及 `libwebkit2gtk-4.1-dev`；Windows 需启用 WebView2 运行时。

---

## 10. 前置准备、Skills 矩阵与项目规范（已落地）

在启动 Phase 1 MVP 编码前，已按技术栈（Tauri v2 + Rust + React/TypeScript/Tailwind + 三端托盘）完成以下工程前置准备：

### 10.1 仓库与工程约束
- **Git 初始化**：已执行 `git init -b main` 并配置 `.gitignore`（忽略 Rust `target/`、`node_modules/`、`apps/desktop/src-tauri/gen/`、沙箱临时状态与系统噪声文件），确保工作区级 `.agents/` 配置可被自动发现。
- **项目级铁律 [`AGENTS.md`](../AGENTS.md)**：常驻约束纯 Toolbar 形态、无 Git 依赖、三端隔离目录（`~/.kitbar` / `%LOCALAPPDATA%\Kitbar`）、OS 级防残留进程树回收、不可变版本槽位与提交前编译/测试门禁。

### 10.2 工作区级 Skills 矩阵（`.agents/skills/`）

| 来源 / 类型 | Skill 名称 | 覆盖技术域与职责 |
| :--- | :--- | :--- |
| **Kitbar 自建专属** | `kitbar-cross-platform-daemon` | `kitbard` 本地 IPC（UDS / Named Pipe）、Unix `killpg` & Windows Job Object、原子槽位切换、三端托盘坐标与生命周期规范 |
| **Kitbar 自建专属** | `kitbar-manifest-authoring` | 团队内研系统（`daemon` / `cli` / `runtime`）无 Git 接入清单编写、变量占位符、健康检查与幂等 `bootstrap` 规范 |
| **社区精选（Tauri v2）** | `tauri-app-system-tray` | Tauri v2 三端系统托盘事件、菜单与窗口隐藏/弹出跨平台差异 |
| **社区精选（Tauri v2）** | `tauri-ipc` | 前端 `invoke`、Rust `#[tauri::command]`、状态管理与类型安全 IPC 通信 |
| **社区精选（Tauri v2）** | `tauri-security` | Tauri v2 默认拒绝权限模型（`capabilities/`）、Command 授权与安全边界 |
| **社区精选（Rust）** | `m06-error-handling` | `thiserror` / `Result` 分层错误建模与错误上下文传播规范 |
| **社区精选（Rust）** | `m07-concurrency` | Tokio 异步并发、`Send`/`Sync`、通道与锁粒度防死锁最佳实践 |
| **社区精选（前端 UI）** | `frontend-design` | 360px 固定浅色托盘 Popover 的高质量视觉排版与克制交互设计 |
| **社区精选（前端性能）** | `vercel-react-best-practices` | 避免高频 IPC 状态更新与实时日志流触发无效重渲染 |

### 10.3 互补的全局/内置 Skills 与本机工具链
- **内置/全局互补 Skills**：`cua-driver` / `orca-computer-use`（桌面 GUI 无障碍树与菜单栏 Popover 验收）、`ego-browser`（WebView 与本地服务控制台调试）、`self-improvement`（跨端排障经验沉淀）、`pencil` / `archify`（图形与架构图辅助）。
- **本机已验证工具链**：`node v26.13.1`、`pnpm 10.32.1`、`rustc 1.94.1`、`cargo 1.94.1`；后续将在 `apps/desktop` 中通过 `@tauri-apps/cli` 锁定 Tauri v2 CLI 版本。
