const REPO = "IECOI/kitbar";
const RELEASE_FALLBACK_URL = `https://github.com/${REPO}/releases/latest`;

const MANIFEST_EXAMPLES = {
  daemon: {
    filename: "manifest.json · daemon",
    title: "本地常驻服务、Web 控制台与代理网关",
    body: "由 Rust 守护进程 kitbard 按依赖拓扑自动拉起，内置 HTTP / TCP 健康探针、退避重启、按大小轮转日志以及浏览器控制台快捷入口。",
    points: [
      "支持多分支切换（stable / beta / 特性分支）与任意历史版本回滚",
      "升级时先下载解压新槽位，再优雅停旧起新，避免文件被占用",
      "持久化目录 data/ 跨版本升级与回滚完整保留",
    ],
    code: `{
  "schema_version": "1",
  "id": "im-local-gateway",
  "version": "1.4.2",
  "kind": "daemon",
  "service": {
    "command": "./bin/gateway",
    "args": ["serve", "--port", "18080"],
    "ports": [18080],
    "graceful_shutdown_ms": 5000,
    "healthcheck": {
      "type": "http",
      "url": "http://127.0.0.1:18080/healthz",
      "interval_ms": 5000
    }
  },
  "actions": [
    { "id": "open-console", "label": "打开控制台", "type": "open_url", "target": "http://127.0.0.1:18080" }
  ]
}`,
  },
  cli: {
    filename: "manifest.json · cli",
    title: "版本隔离的团队自研 CLI 工具链",
    body: "将团队命令行工具统一安装到 ~/.kitbar/bin/ Shim 入口，切换版本或分支无需手工修改 PATH，也不会污染系统全局目录。",
    points: [
      "Unix 生成可执行 Shell Shim，Windows 生成 .cmd 包装脚本",
      "自动注入团队 shared_env 与所依赖 runtime 的环境变量",
      "保留最近版本槽位，排查回归问题时可秒级切换",
    ],
    code: `{
  "schema_version": "1",
  "id": "im-cli",
  "version": "2.1.0",
  "kind": "cli",
  "shims": [
    {
      "name": "im",
      "target": "./bin/im-cli",
      "default_args": []
    }
  ],
  "actions": [
    { "id": "copy-cmd", "label": "复制示例命令", "type": "copy_text", "target": "im doctor" }
  ]
}`,
  },
  runtime: {
    filename: "manifest.json · runtime",
    title: "共享研发底座、环境变量与内部证书",
    body: "统一分发团队所需的便携运行时、内部 CA 根证书与幂等 bootstrap 初始化钩子，新人双击打开 Kitbar 即可就绪。",
    points: [
      "启动编排流水线优先校验并就绪 runtime 底座",
      "支持 env_exports 与 path_exports 自动透传给下游服务与 CLI",
      "幂等 bootstrap 钩子保障重复启动安全无副作用",
    ],
    code: `{
  "schema_version": "1",
  "id": "team-base-env",
  "version": "1.0.0",
  "kind": "runtime",
  "env_exports": {
    "NODE_EXTRA_CA_CERTS": "\${KITBAR_SYSTEM_CURRENT}/certs/team-internal-ca.pem",
    "TEAM_RUNTIME_ROOT": "\${KITBAR_SYSTEM_CURRENT}"
  },
  "path_exports": ["./node/bin", "./uv"],
  "bootstrap": [
    {
      "id": "apply-env",
      "command": "./scripts/apply-env",
      "args": ["--data-dir", "\${KITBAR_DATA_DIR}"],
      "run_once_per_version": false
    }
  ]
}`,
  },
};

function formatBytes(bytes) {
  if (!Number.isFinite(bytes) || bytes <= 0) return "";
  const mb = bytes / (1024 * 1024);
  return `${mb.toFixed(1)} MB`;
}

function detectPlatformKey() {
  const ua = (navigator.userAgent || "").toLowerCase();
  const platform = (
    (navigator.userAgentData && navigator.userAgentData.platform) ||
    navigator.platform ||
    ""
  ).toLowerCase();

  if (platform.includes("win") || ua.includes("windows")) {
    return "windows-x64";
  }
  if (platform.includes("linux") || ua.includes("linux")) {
    return "linux-x64";
  }
  if (platform.includes("mac") || ua.includes("mac os")) {
    if (ua.includes("arm") || ua.includes("aarch64")) {
      return "macos-arm64";
    }
    return "macos-arm64";
  }
  return "macos-arm64";
}

function matchAsset(platformKey, assets) {
  const list = Array.isArray(assets) ? assets : [];
  const findBy = (fn) => list.find((a) => fn(String(a.name || "").toLowerCase()));

  switch (platformKey) {
    case "macos-arm64":
      return findBy((n) => n.endsWith(".dmg") && (n.includes("aarch64") || n.includes("arm64")));
    case "macos-x64":
      return findBy((n) => n.endsWith(".dmg") && (n.includes("x64") || n.includes("x86_64")));
    case "windows-x64":
      return (
        findBy((n) => n.endsWith("-setup.exe") || (n.endsWith(".exe") && n.includes("x64"))) ||
        findBy((n) => n.endsWith(".msi"))
      );
    case "linux-x64":
      return findBy((n) => n.endsWith(".appimage")) || findBy((n) => n.endsWith(".deb"));
    default:
      return null;
  }
}

const PLATFORM_LABELS = {
  "macos-arm64": "下载 macOS (Apple Silicon)",
  "macos-x64": "下载 macOS (Intel)",
  "windows-x64": "下载 Windows (x64)",
  "linux-x64": "下载 Linux (x64)",
};

function applyPlatformHighlight(platformKey, releaseData) {
  const rows = document.querySelectorAll(".download-row[data-platform]");
  rows.forEach((row) => {
    const key = row.getAttribute("data-platform");
    row.classList.toggle("is-recommended", key === platformKey);
    const metaEl = row.querySelector(".dl-file");
    const linkEl = row.querySelector("a.btn-row");
    if (!releaseData) return;

    const asset = matchAsset(key, releaseData.assets);
    if (asset && linkEl) {
      linkEl.href = asset.browser_download_url;
      if (metaEl) {
        const sizeText = formatBytes(asset.size);
        metaEl.textContent = sizeText ? `${asset.name} (${sizeText})` : asset.name;
      }
    } else if (metaEl) {
      metaEl.textContent = releaseData.draft
        ? "构建中，请稍后刷新"
        : "前往 Releases 查看资产";
    }
  });

  const primaryBtn = document.getElementById("primary-download-btn");
  const primaryLabel = document.getElementById("primary-download-label");
  const primaryMeta = document.getElementById("primary-download-meta");
  if (primaryLabel && PLATFORM_LABELS[platformKey]) {
    primaryLabel.textContent = PLATFORM_LABELS[platformKey];
  }
  if (primaryBtn && releaseData) {
    const asset = matchAsset(platformKey, releaseData.assets);
    if (asset) {
      primaryBtn.href = asset.browser_download_url;
      if (primaryMeta) {
        const sizeText = formatBytes(asset.size);
        primaryMeta.textContent = `${releaseData.tag_name} · ${asset.name}${sizeText ? ` · ${sizeText}` : ""} · 免 Git 分发`;
      }
    }
  }
}

async function hydrateLatestRelease() {
  const detectedKey = detectPlatformKey();
  applyPlatformHighlight(detectedKey, null);

  if (navigator.userAgentData && navigator.userAgentData.getHighEntropyValues) {
    navigator.userAgentData
      .getHighEntropyValues(["architecture", "platform"])
      .then((hints) => {
        if (
          String(hints.platform || "").toLowerCase().includes("mac") &&
          String(hints.architecture || "").toLowerCase().includes("x86")
        ) {
          applyPlatformHighlight("macos-x64", window.__kitbarRelease || null);
        }
      })
      .catch(() => {});
  }

  try {
    let res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`, {
      headers: { Accept: "application/vnd.github+json" },
    });
    let data = null;
    if (res.ok) {
      data = await res.json();
    } else {
      res = await fetch(`https://api.github.com/repos/${REPO}/releases`, {
        headers: { Accept: "application/vnd.github+json" },
      });
      if (res.ok) {
        const list = await res.json();
        data = Array.isArray(list) ? list.find((r) => !r.draft) || null : null;
      }
    }

    if (!data || !data.tag_name) return;
    window.__kitbarRelease = data;

    const tagEl = document.getElementById("release-tag");
    const dateEl = document.getElementById("release-date");
    const heroVerEl = document.getElementById("hero-version-text");
    if (tagEl) tagEl.textContent = data.tag_name;
    if (heroVerEl) {
      heroVerEl.textContent = `最新版本 ${data.tag_name} · macOS / Windows / Linux`;
    }
    if (dateEl && data.published_at) {
      const dt = new Date(data.published_at);
      if (!Number.isNaN(dt.getTime())) {
        dateEl.textContent = `发布于 ${dt.toISOString().slice(0, 10)}`;
      }
    }

    const activeKey = document
      .querySelector(".download-row.is-recommended")
      ?.getAttribute("data-platform") || detectedKey;
    applyPlatformHighlight(activeKey, data);
  } catch {
    const primaryBtn = document.getElementById("primary-download-btn");
    if (primaryBtn) primaryBtn.href = RELEASE_FALLBACK_URL;
  }
}

function setupPopoverDemo() {
  const tabs = document.querySelectorAll("[data-pop-tab]");
  const panels = document.querySelectorAll("[data-pop-panel]");
  tabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      const target = tab.getAttribute("data-pop-tab");
      tabs.forEach((t) => {
        const active = t === tab;
        t.classList.toggle("active", active);
        t.setAttribute("aria-selected", String(active));
      });
      panels.forEach((p) => {
        p.hidden = p.getAttribute("data-pop-panel") !== target;
      });
    });
  });

  let gwVersion = "1.0.0";
  let gwRunning = true;
  let upgrading = false;

  const trayDot = document.getElementById("demo-tray-dot");
  const headerDot = document.getElementById("demo-header-dot");
  const gwDot = document.getElementById("demo-gw-dot");
  const gwVer = document.getElementById("demo-gw-ver");
  const gwMeta = document.getElementById("demo-gw-meta");
  const notice = document.getElementById("demo-notice");
  const upgradeBtn = document.getElementById("demo-upgrade-btn");
  const toggleBtn = document.getElementById("demo-toggle-btn");
  const rollbackBtn = document.getElementById("demo-rollback-btn");
  const slotHint = document.getElementById("demo-slot-hint");
  const logBox = document.getElementById("demo-log-box");

  function appendLog(line) {
    if (!logBox) return;
    const row = document.createElement("div");
    const stamp = new Date().toTimeString().slice(0, 8);
    row.textContent = `[${stamp}] ${line}`;
    logBox.appendChild(row);
    while (logBox.children.length > 8) {
      logBox.removeChild(logBox.firstElementChild);
    }
  }

  function renderDemo() {
    if (!gwVer || !gwMeta || !toggleBtn || !upgradeBtn || !rollbackBtn || !slotHint) return;
    gwVer.textContent = `v${gwVersion}`;
    toggleBtn.textContent = gwRunning ? "停止" : "启动";
    upgradeBtn.hidden = gwVersion === "1.1.0" || upgrading;
    rollbackBtn.hidden = gwVersion !== "1.1.0" || upgrading;
    slotHint.textContent = upgrading ? "切换槽位中" : `槽位 releases/${gwVersion}`;

    const dotState = upgrading ? "busy" : gwRunning ? "healthy" : "stopped";
    if (gwDot) gwDot.className = `status-dot ${dotState}`;
    if (headerDot) headerDot.className = `status-dot ${dotState}`;
    if (trayDot) trayDot.className = `tray-dot ${dotState === "healthy" ? "" : dotState}`;

    if (upgrading) {
      gwMeta.textContent = "daemon · 下载校验 SHA256 并原子切换 current...";
    } else if (gwRunning) {
      gwMeta.textContent = "daemon · 端口 18080 · 运行中 · 健康 200 OK";
    } else {
      gwMeta.textContent = "daemon · 已停止 · 进程树与端口已回收";
    }

    if (notice) {
      if (upgrading) {
        notice.className = "pop-notice";
        notice.textContent = "正在升级 IM 本地联调网关（data/ 完整保留）";
      } else if (gwVersion === "1.1.0") {
        notice.className = "pop-notice done";
        notice.textContent = "已升级至 v1.1.0，可随时在详情页一键回滚";
      } else {
        notice.className = "pop-notice";
        notice.textContent = "发现 1 个可用更新（免 Git · 来自团队 Registry）";
      }
    }
  }

  upgradeBtn?.addEventListener("click", () => {
    if (upgrading) return;
    upgrading = true;
    renderDemo();
    appendLog("INFO updater: downloading demo-gateway-1.1.0.tar.gz");
    setTimeout(() => {
      appendLog("INFO slots: sha256 verified, extracted releases/1.1.0/");
      appendLog("INFO supervisor: killpg(SIGTERM) old process group");
      gwVersion = "1.1.0";
      gwRunning = true;
      upgrading = false;
      renderDemo();
      appendLog("INFO demo-gateway: listening on 127.0.0.1:18080 (v1.1.0)");
    }, 650);
  });

  rollbackBtn?.addEventListener("click", () => {
    if (upgrading) return;
    gwVersion = "1.0.0";
    gwRunning = true;
    renderDemo();
    appendLog("INFO slots: atomic rollback current -> releases/1.0.0");
  });

  toggleBtn?.addEventListener("click", () => {
    if (upgrading) return;
    gwRunning = !gwRunning;
    renderDemo();
    appendLog(
      gwRunning
        ? `INFO demo-gateway: started v${gwVersion} on port 18080`
        : "INFO supervisor: process group terminated, port 18080 released",
    );
  });

  renderDemo();
}

function setupManifestTabs() {
  const tabs = document.querySelectorAll("[data-kind]");
  const titleEl = document.getElementById("kind-title");
  const bodyEl = document.getElementById("kind-body");
  const pointsEl = document.getElementById("kind-points");
  const filenameEl = document.getElementById("kind-filename");
  const codeEl = document.getElementById("manifest-code");

  function renderKind(key) {
    const item = MANIFEST_EXAMPLES[key];
    if (!item) return;
    if (titleEl) titleEl.textContent = item.title;
    if (bodyEl) bodyEl.textContent = item.body;
    if (filenameEl) filenameEl.textContent = item.filename;
    if (codeEl) codeEl.textContent = item.code;
    if (pointsEl) {
      pointsEl.innerHTML = "";
      item.points.forEach((txt) => {
        const li = document.createElement("li");
        li.textContent = txt;
        pointsEl.appendChild(li);
      });
    }
  }

  tabs.forEach((tab) => {
    tab.addEventListener("click", () => {
      const key = tab.getAttribute("data-kind");
      tabs.forEach((t) => {
        const active = t === tab;
        t.classList.toggle("active", active);
        t.setAttribute("aria-selected", String(active));
      });
      renderKind(key);
    });
  });

  renderKind("daemon");
}

function setupCopyButtons() {
  document.querySelectorAll(".copy-btn[data-copy-target]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const targetId = btn.getAttribute("data-copy-target");
      const target = targetId ? document.getElementById(targetId) : null;
      if (!target) return;
      try {
        await navigator.clipboard.writeText(target.textContent || "");
        const prev = btn.textContent;
        btn.textContent = "已复制";
        setTimeout(() => {
          btn.textContent = prev;
        }, 1200);
      } catch {
        btn.textContent = "复制失败";
        setTimeout(() => {
          btn.textContent = "复制";
        }, 1200);
      }
    });
  });
}

setupPopoverDemo();
setupManifestTabs();
setupCopyButtons();
hydrateLatestRelease();
