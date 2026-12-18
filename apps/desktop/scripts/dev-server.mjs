import { execFileSync, spawn } from "node:child_process";
import http from "node:http";
import net from "node:net";
import path from "node:path";
import { fileURLToPath } from "node:url";

const PORT = 14210;
const HOST = "127.0.0.1";
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const desktopRoot = path.resolve(__dirname, "..");

function isPortListening(port, host) {
  return new Promise((resolve) => {
    const socket = net.connect({ port, host });
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });
}

function isKitbarViteRunning(port, host) {
  return new Promise((resolve) => {
    const req = http.get(`http://${host}:${port}/`, { timeout: 1000 }, (res) => {
      let body = "";
      res.setEncoding("utf8");
      res.on("data", (chunk) => {
        if (body.length < 4096) body += chunk;
      });
      res.on("end", () => {
        resolve(res.statusCode === 200 && body.includes("<title>Kitbar</title>"));
      });
    });
    req.on("error", () => resolve(false));
    req.on("timeout", () => {
      req.destroy();
      resolve(false);
    });
  });
}

async function cleanupSuspendedLocalVite(port) {
  if (process.platform === "win32") {
    return false;
  }
  try {
    const pidsRaw = execFileSync(
      "lsof",
      ["-nP", "-t", `-iTCP:${port}`, "-sTCP:LISTEN"],
      { encoding: "utf8" },
    ).trim();
    if (!pidsRaw) return false;

    let killedAny = false;
    for (const pidStr of pidsRaw.split(/\s+/)) {
      const pid = Number(pidStr);
      if (!Number.isInteger(pid) || pid <= 0 || pid === process.pid) continue;
      const cmd = execFileSync("ps", ["-p", String(pid), "-o", "command="], {
        encoding: "utf8",
      }).trim();
      if (cmd.includes(desktopRoot) && cmd.includes("vite")) {
        console.log(`[kitbar-dev] 检测到僵死/挂起的本地 Vite 进程 (PID ${pid})，正在清理...`);
        process.kill(pid, "SIGKILL");
        killedAny = true;
      }
    }
    if (!killedAny) return false;

    for (let i = 0; i < 20; i++) {
      if (!(await isPortListening(port, HOST))) {
        return true;
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    return !(await isPortListening(port, HOST));
  } catch {
    return false;
  }
}

async function main() {
  const occupied = await isPortListening(PORT, HOST);
  if (occupied) {
    if (await isKitbarViteRunning(PORT, HOST)) {
      console.log(`[kitbar-dev] 检测到端口 ${PORT} 已有 Kitbar Vite 服务，直接复用。`);
      const keepAlive = setInterval(() => {}, 60_000);
      const stop = () => {
        clearInterval(keepAlive);
        process.exit(0);
      };
      process.on("SIGINT", stop);
      process.on("SIGTERM", stop);
      process.on("SIGHUP", stop);
      return;
    }

    const freed = await cleanupSuspendedLocalVite(PORT);
    if (!freed) {
      console.error(`[kitbar-dev] 端口 ${PORT} 已被其他进程占用，请先释放或修改 devUrl 端口。`);
      process.exit(1);
    }
  }

  const viteBin = path.join(desktopRoot, "node_modules", "vite", "bin", "vite.js");
  const child = spawn(process.execPath, [viteBin, "--host", HOST], {
    cwd: desktopRoot,
    stdio: "inherit",
  });

  const cleanup = (signal) => {
    if (!child.killed) {
      child.kill(signal || "SIGTERM");
    }
  };

  process.on("SIGINT", () => cleanup("SIGINT"));
  process.on("SIGTERM", () => cleanup("SIGTERM"));
  process.on("SIGHUP", () => cleanup("SIGHUP"));
  process.on("exit", () => cleanup("SIGTERM"));

  child.on("exit", (code) => {
    process.exit(code ?? 0);
  });
}

main().catch((err) => {
  console.error("[kitbar-dev] 启动 Vite 开发服务失败:", err);
  process.exit(1);
});
