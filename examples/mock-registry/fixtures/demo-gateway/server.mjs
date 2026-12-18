import fs from "node:fs";
import http from "node:http";
import path from "node:path";

function parseArgs(argv) {
  const out = { port: 18080, version: "1.0.0" };
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === "--port" && argv[i + 1]) {
      out.port = Number(argv[i + 1]);
      i += 1;
    } else if (argv[i] === "--version" && argv[i + 1]) {
      out.version = argv[i + 1];
      i += 1;
    }
  }
  return out;
}

const opts = parseArgs(process.argv.slice(2));
const port = Number(process.env.DEMO_GATEWAY_PORT || opts.port || 18080);
const version = process.env.DEMO_GATEWAY_VERSION || opts.version || "1.0.0";
const dataDir = process.env.KITBAR_DATA_DIR || process.cwd();
const teamEnv = process.env.TEAM_ENV || "unset";
const caCert = process.env.NODE_EXTRA_CA_CERTS || "unset";

fs.mkdirSync(dataDir, { recursive: true });
const counterPath = path.join(dataDir, "state-counter.json");
let bootCount = 0;
if (fs.existsSync(counterPath)) {
  try {
    bootCount = JSON.parse(fs.readFileSync(counterPath, "utf8")).bootCount || 0;
  } catch {
    bootCount = 0;
  }
}
bootCount += 1;
fs.writeFileSync(
  counterPath,
  JSON.stringify({ bootCount, lastVersion: version, updatedAt: new Date().toISOString() }, null, 2),
);

const server = http.createServer((req, res) => {
  if (req.url === "/healthz") {
    res.writeHead(200, { "Content-Type": "application/json; charset=utf-8" });
    res.end(
      JSON.stringify({
        status: "ok",
        version,
        pid: process.pid,
        bootCount,
        teamEnv,
      }),
    );
    return;
  }

  res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
  res.end(`<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8" />
  <title>IM 本地联调网关 v${version}</title>
  <style>
    body { font-family: -apple-system, BlinkMacSystemFont, "PingFang SC", sans-serif; background: #F6F8FB; color: #0F172A; margin: 40px; }
    .card { max-width: 520px; background: #fff; border: 1px solid #E2E8F0; border-radius: 14px; padding: 24px; box-shadow: 0 8px 24px rgba(15,23,42,.06); }
    .badge { display: inline-block; padding: 3px 10px; border-radius: 999px; background: #DCFCE7; color: #166534; font-size: 12px; font-weight: 600; }
    code { background: #F1F5F9; padding: 2px 6px; border-radius: 6px; font-size: 13px; }
  </style>
</head>
<body>
  <div class="card">
    <span class="badge">运行中 · 健康 200 OK</span>
    <h2>IM 本地联调网关 v${version}</h2>
    <p>进程 PID：<code>${process.pid}</code></p>
    <p>累计启动次数（data/ 持久化）：<code>${bootCount}</code></p>
    <p>TEAM_ENV：<code>${teamEnv}</code></p>
    <p>内部证书路径：<code>${caCert}</code></p>
    <p>持久化目录：<code>${dataDir}</code></p>
  </div>
</body>
</html>`);
});

server.listen(port, "127.0.0.1", () => {
  console.log(`[INFO] demo-gateway v${version} listening on http://127.0.0.1:${port} (pid=${process.pid}, bootCount=${bootCount})`);
});

function shutdown(sig) {
  console.log(`[INFO] received ${sig}, shutting down demo-gateway v${version}`);
  server.close(() => process.exit(0));
  setTimeout(() => process.exit(0), 800).unref();
}

process.on("SIGTERM", () => shutdown("SIGTERM"));
process.on("SIGINT", () => shutdown("SIGINT"));
