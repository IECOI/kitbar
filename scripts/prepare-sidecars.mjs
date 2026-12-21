import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");
const binOutDir = path.join(repoRoot, "apps/desktop/src-tauri/binaries");

function printHelp() {
  console.log(`Usage: node scripts/prepare-sidecars.mjs [options]

Build kitbard and kitbar-cli and copy them into apps/desktop/src-tauri/binaries/
with Tauri externalBin target-triple suffixes.

Options:
  --target <triple>          Rust target triple (defaults to host from rustc -vV)
  --profile <release|debug>  Cargo build profile (default: release)
  -h, --help                 Show this help message`);
}

function parseArgs(argv) {
  let target = null;
  let profile = "release";

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "-h" || arg === "--help") {
      printHelp();
      process.exit(0);
    } else if (arg === "--target") {
      target = argv[i + 1] ?? "";
      i += 1;
    } else if (arg.startsWith("--target=")) {
      target = arg.slice("--target=".length);
    } else if (arg === "--profile") {
      profile = argv[i + 1] ?? "";
      i += 1;
    } else if (arg.startsWith("--profile=")) {
      profile = arg.slice("--profile=".length);
    } else {
      throw new Error(`Unknown option: ${arg}`);
    }
  }

  if (profile !== "release" && profile !== "debug") {
    throw new Error(`Invalid profile "${profile}". Expected "release" or "debug".`);
  }

  if (target !== null && target.trim() === "") {
    throw new Error("Option --target requires a non-empty Rust target triple.");
  }

  return { target: target ? target.trim() : null, profile };
}

function detectHostTriple() {
  const res = spawnSync("rustc", ["-vV"], { encoding: "utf8" });
  if (res.status !== 0) {
    throw new Error(`Failed to run rustc -vV: ${res.stderr || res.error?.message || "unknown error"}`);
  }
  const match = res.stdout.match(/^host:\s*(\S+)\s*$/m);
  if (!match) {
    throw new Error("Could not parse host triple from rustc -vV output.");
  }
  return match[1];
}

function main() {
  const { target: explicitTarget, profile } = parseArgs(process.argv.slice(2));
  const triple = explicitTarget ?? detectHostTriple();
  const isWindows = triple.includes("windows");
  const ext = isWindows ? ".exe" : "";

  const cargoArgs = ["build", "-p", "kitbard", "-p", "kitbar-cli"];
  if (profile === "release") {
    cargoArgs.push("--release");
  }
  if (explicitTarget) {
    cargoArgs.push("--target", explicitTarget);
  }

  console.log(`[prepare-sidecars] Building sidecars for ${triple} (${profile})...`);
  const build = spawnSync("cargo", cargoArgs, {
    cwd: repoRoot,
    stdio: "inherit",
  });
  if (build.status !== 0) {
    process.exit(build.status ?? 1);
  }

  const targetDir = explicitTarget
    ? path.join(repoRoot, "target", explicitTarget, profile)
    : path.join(repoRoot, "target", profile);

  fs.mkdirSync(binOutDir, { recursive: true });

  for (const name of ["kitbard", "kitbar"]) {
    const src = path.join(targetDir, `${name}${ext}`);
    const dst = path.join(binOutDir, `${name}-${triple}${ext}`);
    if (!fs.existsSync(src)) {
      throw new Error(`Expected built binary not found: ${src}`);
    }
    fs.copyFileSync(src, dst);
    if (!isWindows) {
      fs.chmodSync(dst, 0o755);
    }
    console.log(`[prepare-sidecars] Copied ${path.relative(repoRoot, src)} -> ${path.relative(repoRoot, dst)}`);
  }
}

try {
  main();
} catch (err) {
  console.error(`[prepare-sidecars] Error: ${err instanceof Error ? err.message : String(err)}`);
  process.exit(1);
}
