import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { buildTarGz } from "./lib/tar-gz.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const port = Number(process.env.MOCK_REGISTRY_PORT || 19876);
const gatewayPort = Number(process.env.DEMO_GATEWAY_PORT || 18080);
const baseUrl = `http://127.0.0.1:${port}`;

let activeGatewayVersion = process.env.INITIAL_GATEWAY_VERSION || "1.0.0";

function sha256(buf) {
  return crypto.createHash("sha256").update(buf).digest("hex");
}

function makeAllPlatformArtifacts(url, hash) {
  const spec = { url, sha256: hash };
  return {
    "darwin-arm64": spec,
    "darwin-x64": spec,
    "windows-x64": spec,
    "linux-x64": spec,
  };
}

function buildBundles() {
  const caCert = fs.readFileSync(
    path.join(__dirname, "fixtures/demo-env/certs/team-internal-ca.pem"),
  );
  const applyEnv = fs.readFileSync(
    path.join(__dirname, "fixtures/demo-env/scripts/apply-env.mjs"),
  );
  const envTar = buildTarGz([
    { path: "certs/team-internal-ca.pem", content: caCert, mode: 0o644 },
    { path: "scripts/apply-env.mjs", content: applyEnv, mode: 0o755 },
  ]);

  const gatewayServer = fs.readFileSync(
    path.join(__dirname, "fixtures/demo-gateway/server.mjs"),
  );
  const gwVersions = ["1.0.0", "1.1.0", "1.2.0-beta.1", "1.2.0-ws-v2.1"];
  const gwTars = Object.fromEntries(
    gwVersions.map((ver) => [
      ver,
      buildTarGz([
        { path: "server.mjs", content: gatewayServer, mode: 0o755 },
        { path: "VERSION", content: `${ver}\n`, mode: 0o644 },
      ]),
    ]),
  );

  const cliScript = fs.readFileSync(
    path.join(__dirname, "fixtures/demo-cli/demo-cli.mjs"),
  );
  const cli100Tar = buildTarGz([
    { path: "bin/demo-cli", content: cliScript, mode: 0o755 },
  ]);
  const cli110BetaTar = buildTarGz([
    { path: "bin/demo-cli", content: cliScript, mode: 0o755 },
  ]);

  const releaseNotesByGwVersion = {
    "1.0.0": {
      branch: "stable",
      published_at: "2026-12-01T10:00:00Z",
      release_notes: {
        summary: "初始稳定版本，提供本地 HTTP 代理与 /healthz 探活接口",
        highlights: [
          "默认监听本地环回端口并支持健康检查端点",
          "自动注入团队基础环境变量与证书路径",
        ],
        breaking_changes: [],
        body: "适用于日常本地联调的标准基线版本。",
        url: `http://127.0.0.1:${gatewayPort}`,
      },
    },
    "1.1.0": {
      branch: "stable",
      published_at: "2026-12-10T10:00:00Z",
      release_notes: {
        summary: "优化代理转发延迟与优雅关闭耗时",
        highlights: [
          "请求日志增加耗时与实例版本标签",
          "SIGTERM 优雅关闭延迟降低至 50ms 以内",
        ],
        breaking_changes: [],
        body: "推荐所有稳定通道成员升级至此版本，无需修改本地配置。",
        url: `http://127.0.0.1:${gatewayPort}`,
      },
    },
    "1.2.0-beta.1": {
      branch: "beta",
      published_at: "2026-12-16T14:30:00Z",
      release_notes: {
        summary: "引入实验性链路追踪与多上游路由热重载",
        highlights: [
          "新增请求级 Trace-Id 透传调试面板",
          "支持不中断连接的路由规则热刷新",
        ],
        breaking_changes: [
          "响应头 X-Proxy-Mode 已统一更名为 X-Kitbar-Gateway-Mode",
        ],
        body: "面向先行体验小组开放测试，若遇异常可在详情页一键切换回 stable 分支。",
        url: `http://127.0.0.1:${gatewayPort}`,
      },
    },
    "1.2.0-ws-v2.1": {
      branch: "feat/ws-v2",
      published_at: "2026-12-18T09:00:00Z",
      release_notes: {
        summary: "IM 长连接协议 v2 帧压缩特性联调包",
        highlights: [
          "支持 WS v2 二进制帧心跳探测与断线快速重连",
          "内置长连接压测回放开关",
        ],
        breaking_changes: [
          "仅兼容 IM 服务端 ws-v2 联调环境，不兼容旧版 v1 握手帧",
        ],
        body: "供 IM 长连接专项小组验证特性分支使用。",
      },
    },
  };

  return {
    releaseNotesByGwVersion,
    artifacts: {
      "/artifacts/demo-env-1.0.0.tar.gz": envTar,
      "/artifacts/demo-gateway-1.0.0.tar.gz": gwTars["1.0.0"],
      "/artifacts/demo-gateway-1.1.0.tar.gz": gwTars["1.1.0"],
      "/artifacts/demo-gateway-1.2.0-beta.1.tar.gz": gwTars["1.2.0-beta.1"],
      "/artifacts/demo-gateway-1.2.0-ws-v2.1.tar.gz": gwTars["1.2.0-ws-v2.1"],
      "/artifacts/demo-cli-1.0.0.tar.gz": cli100Tar,
      "/artifacts/demo-cli-1.1.0-beta.1.tar.gz": cli110BetaTar,
    },
    manifests: {
      "/systems/demo-env/1.0.0/manifest.json": {
        schema_version: "1",
        id: "demo-env",
        version: "1.0.0",
        kind: "runtime",
        branch: "stable",
        published_at: "2026-12-01T08:00:00Z",
        release_notes: {
          summary: "初始化团队内部 CA 证书与共用环境变量",
          highlights: [
            "自动导出 NODE_EXTRA_CA_CERTS 与 TEAM_RUNTIME_READY",
            "在 data/ 目录生成幂等环境初始化标记",
          ],
          breaking_changes: [],
        },
        artifacts: makeAllPlatformArtifacts(
          `${baseUrl}/artifacts/demo-env-1.0.0.tar.gz`,
          sha256(envTar),
        ),
        env_exports: {
          NODE_EXTRA_CA_CERTS: "${KITBAR_SYSTEM_CURRENT}/certs/team-internal-ca.pem",
          TEAM_RUNTIME_READY: "true",
        },
        bootstrap: [
          {
            id: "apply-team-env",
            command: "node",
            args: ["./scripts/apply-env.mjs"],
            run_once_per_version: false,
          },
        ],
        actions: [],
      },
      "/systems/demo-gateway/1.0.0/manifest.json": buildGatewayManifest(
        "1.0.0",
        gwTars["1.0.0"],
        releaseNotesByGwVersion["1.0.0"],
      ),
      "/systems/demo-gateway/1.1.0/manifest.json": buildGatewayManifest(
        "1.1.0",
        gwTars["1.1.0"],
        releaseNotesByGwVersion["1.1.0"],
      ),
      "/systems/demo-gateway/1.2.0-beta.1/manifest.json": buildGatewayManifest(
        "1.2.0-beta.1",
        gwTars["1.2.0-beta.1"],
        releaseNotesByGwVersion["1.2.0-beta.1"],
      ),
      "/systems/demo-gateway/1.2.0-ws-v2.1/manifest.json": buildGatewayManifest(
        "1.2.0-ws-v2.1",
        gwTars["1.2.0-ws-v2.1"],
        releaseNotesByGwVersion["1.2.0-ws-v2.1"],
      ),
      "/systems/demo-cli/1.0.0/manifest.json": buildCliManifest("1.0.0", cli100Tar, "stable", {
        summary: "团队日常联调命令行基线版本",
        highlights: ["免手工配置 PATH，自动继承团队共享环境变量与 CA 证书"],
        breaking_changes: [],
      }),
      "/systems/demo-cli/1.1.0-beta.1/manifest.json": buildCliManifest(
        "1.1.0-beta.1",
        cli110BetaTar,
        "beta",
        {
          summary: "CLI beta 预览版，增强环境校验输出",
          highlights: ["新增环境变量与证书诊断摘要输出"],
          breaking_changes: [],
        },
      ),
    },
  };
}

function buildCliManifest(version, tarBuf, branch, releaseNotes) {
  return {
    schema_version: "1",
    id: "demo-cli",
    version,
    kind: "cli",
    branch,
    published_at: branch === "beta" ? "2026-12-16T12:00:00Z" : "2026-12-01T09:00:00Z",
    release_notes: releaseNotes,
    env: {
      DEMO_CLI_VERSION: version,
    },
    artifacts: makeAllPlatformArtifacts(
      `${baseUrl}/artifacts/demo-cli-${version}.tar.gz`,
      sha256(tarBuf),
    ),
    shims: [
      {
        name: "demo-cli",
        target: "./bin/demo-cli",
        default_args: [],
      },
    ],
    bootstrap: [
      {
        id: "verify-demo-cli",
        command: "node",
        args: ["./bin/demo-cli", "--version"],
        run_once_per_version: true,
      },
    ],
    actions: [
      {
        id: "copy-cmd",
        label: "复制命令",
        type: "copy_text",
        target: "demo-cli",
      },
    ],
  };
}

function buildGatewayManifest(version, tarBuf, meta) {
  return {
    schema_version: "1",
    id: "demo-gateway",
    version,
    kind: "daemon",
    branch: meta.branch,
    published_at: meta.published_at,
    release_notes: meta.release_notes,
    artifacts: makeAllPlatformArtifacts(
      `${baseUrl}/artifacts/demo-gateway-${version}.tar.gz`,
      sha256(tarBuf),
    ),
    requires: [{ system_id: "demo-env", min_version: "1.0.0" }],
    env: {
      DEMO_GATEWAY_VERSION: version,
      DEMO_GATEWAY_PORT: String(gatewayPort),
    },
    service: {
      command: "node",
      args: ["./server.mjs", "--port", String(gatewayPort), "--version", version],
      ports: [gatewayPort],
      graceful_shutdown_ms: 3000,
      restart_policy: {
        enabled: true,
        max_retries: 3,
        initial_backoff_ms: 500,
        max_backoff_ms: 5000,
      },
      healthcheck: {
        type: "http",
        url: `http://127.0.0.1:${gatewayPort}/healthz`,
        interval_ms: 3000,
        timeout_ms: 1500,
        failure_threshold: 2,
      },
    },
    actions: [
      {
        id: "open-console",
        label: "打开控制台",
        type: "open_url",
        target: `http://127.0.0.1:${gatewayPort}`,
      },
    ],
  };
}

const bundles = buildBundles();

function buildCatalog() {
  const gwNotes = bundles.releaseNotesByGwVersion;
  return {
    schema_version: "1",
    team: "IM-Engineering",
    channel: "stable",
    available_channels: ["stable", "beta"],
    updated_at: new Date().toISOString(),
    shared_env: {
      TEAM_ENV: "dev",
      NO_PROXY: "localhost,127.0.0.1,.internal",
    },
    systems: [
      {
        id: "demo-env",
        name: "IM 研发基础底座",
        description: "统一团队环境变量与内部根证书",
        kind: "runtime",
        latest_version: "1.0.0",
        min_supported_version: "1.0.0",
        auto_start: true,
        required: true,
        depends_on: [],
        manifest_url: `${baseUrl}/systems/demo-env/1.0.0/manifest.json`,
        default_branch: "stable",
        branches: {
          stable: {
            label: "稳定版",
            description: "团队共享基础证书与环境变量基线",
            latest_version: "1.0.0",
            min_supported_version: "1.0.0",
            manifest_url: `${baseUrl}/systems/demo-env/1.0.0/manifest.json`,
            stability: "stable",
          },
        },
        releases: [
          {
            version: "1.0.0",
            branch: "stable",
            manifest_url: `${baseUrl}/systems/demo-env/1.0.0/manifest.json`,
            published_at: "2026-12-01T08:00:00Z",
            release_notes:
              bundles.manifests["/systems/demo-env/1.0.0/manifest.json"].release_notes,
            yanked: false,
          },
        ],
      },
      {
        id: "demo-gateway",
        name: "IM 本地联调网关",
        description: "统一本地代理与 Web 控制台示例服务",
        kind: "daemon",
        latest_version: activeGatewayVersion,
        min_supported_version: "1.0.0",
        auto_start: true,
        required: true,
        depends_on: ["demo-env"],
        manifest_url: `${baseUrl}/systems/demo-gateway/${activeGatewayVersion}/manifest.json`,
        default_branch: "stable",
        branches: {
          stable: {
            label: "稳定版",
            description: "生产联调推荐版本",
            latest_version: activeGatewayVersion,
            min_supported_version: "1.0.0",
            manifest_url: `${baseUrl}/systems/demo-gateway/${activeGatewayVersion}/manifest.json`,
            stability: "stable",
          },
          beta: {
            label: "先行体验版",
            description: "含最新调试面板与路由热重载特性",
            latest_version: "1.2.0-beta.1",
            min_supported_version: "1.2.0-beta.1",
            manifest_url: `${baseUrl}/systems/demo-gateway/1.2.0-beta.1/manifest.json`,
            stability: "beta",
          },
          "feat/ws-v2": {
            label: "特性分支 · WS v2",
            description: "IM 长连接 v2 二进制协议专项联调包",
            latest_version: "1.2.0-ws-v2.1",
            manifest_url: `${baseUrl}/systems/demo-gateway/1.2.0-ws-v2.1/manifest.json`,
            stability: "feature",
          },
        },
        releases: [
          {
            version: "1.2.0-ws-v2.1",
            branch: "feat/ws-v2",
            manifest_url: `${baseUrl}/systems/demo-gateway/1.2.0-ws-v2.1/manifest.json`,
            published_at: gwNotes["1.2.0-ws-v2.1"].published_at,
            release_notes: gwNotes["1.2.0-ws-v2.1"].release_notes,
            yanked: false,
          },
          {
            version: "1.2.0-beta.1",
            branch: "beta",
            manifest_url: `${baseUrl}/systems/demo-gateway/1.2.0-beta.1/manifest.json`,
            published_at: gwNotes["1.2.0-beta.1"].published_at,
            release_notes: gwNotes["1.2.0-beta.1"].release_notes,
            yanked: false,
          },
          {
            version: "1.1.0",
            branch: "stable",
            manifest_url: `${baseUrl}/systems/demo-gateway/1.1.0/manifest.json`,
            published_at: gwNotes["1.1.0"].published_at,
            release_notes: gwNotes["1.1.0"].release_notes,
            yanked: false,
          },
          {
            version: "1.0.0",
            branch: "stable",
            manifest_url: `${baseUrl}/systems/demo-gateway/1.0.0/manifest.json`,
            published_at: gwNotes["1.0.0"].published_at,
            release_notes: gwNotes["1.0.0"].release_notes,
            yanked: false,
          },
        ],
      },
      {
        id: "demo-cli",
        name: "IM 研发工具集 CLI",
        description: "免手工配置 PATH 的团队 CLI 示例",
        kind: "cli",
        latest_version: "1.0.0",
        min_supported_version: "1.0.0",
        auto_start: false,
        required: true,
        depends_on: ["demo-env"],
        manifest_url: `${baseUrl}/systems/demo-cli/1.0.0/manifest.json`,
        default_branch: "stable",
        branches: {
          stable: {
            label: "稳定版",
            latest_version: "1.0.0",
            min_supported_version: "1.0.0",
            manifest_url: `${baseUrl}/systems/demo-cli/1.0.0/manifest.json`,
            stability: "stable",
          },
          beta: {
            label: "先行体验版",
            latest_version: "1.1.0-beta.1",
            manifest_url: `${baseUrl}/systems/demo-cli/1.1.0-beta.1/manifest.json`,
            stability: "beta",
          },
        },
        releases: [
          {
            version: "1.1.0-beta.1",
            branch: "beta",
            manifest_url: `${baseUrl}/systems/demo-cli/1.1.0-beta.1/manifest.json`,
            published_at: "2026-12-16T12:00:00Z",
            release_notes:
              bundles.manifests["/systems/demo-cli/1.1.0-beta.1/manifest.json"]
                .release_notes,
            yanked: false,
          },
          {
            version: "1.0.0",
            branch: "stable",
            manifest_url: `${baseUrl}/systems/demo-cli/1.0.0/manifest.json`,
            published_at: "2026-12-01T09:00:00Z",
            release_notes:
              bundles.manifests["/systems/demo-cli/1.0.0/manifest.json"].release_notes,
            yanked: false,
          },
        ],
      },
    ],
  };
}

const server = http.createServer((req, res) => {
  const urlObj = new URL(req.url || "/", baseUrl);
  const pathname = urlObj.pathname;

  if (req.method === "POST" && pathname === "/_admin/gateway-version") {
    const next = urlObj.searchParams.get("version");
    if (next === "1.0.0" || next === "1.1.0") {
      activeGatewayVersion = next;
      res.writeHead(200, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ ok: true, activeGatewayVersion }));
      console.log(`[mock-registry] demo-gateway latest_version -> ${activeGatewayVersion}`);
    } else {
      res.writeHead(400, { "Content-Type": "application/json" });
      res.end(JSON.stringify({ ok: false, error: "version must be 1.0.0 or 1.1.0" }));
    }
    return;
  }

  if (pathname === "/catalog.json") {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify(buildCatalog(), null, 2));
    return;
  }

  if (bundles.manifests[pathname]) {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.end(JSON.stringify(bundles.manifests[pathname], null, 2));
    return;
  }

  if (bundles.artifacts[pathname]) {
    res.writeHead(200, { "Content-Type": "application/octet-stream" });
    res.end(bundles.artifacts[pathname]);
    return;
  }

  res.writeHead(404, { "Content-Type": "application/json" });
  res.end(JSON.stringify({ error: "not_found", pathname }));
});

server.listen(port, "127.0.0.1", () => {
  console.log(`[mock-registry] listening at ${baseUrl}/catalog.json (gateway=${activeGatewayVersion}, gatewayPort=${gatewayPort})`);
});
