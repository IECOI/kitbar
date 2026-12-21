import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");

const SEMVER_RE =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$/;

function printHelp() {
  console.log(`Usage: node scripts/bump-version.mjs <version>

Update Kitbar version across Cargo.toml, package.json, apps/desktop/package.json,
and apps/desktop/src-tauri/tauri.conf.json.

Examples:
  node scripts/bump-version.mjs 0.2.0
  node scripts/bump-version.mjs v0.2.0-beta.1`);
}

function updateJsonVersion(relPath, nextVersion) {
  const fullPath = path.join(repoRoot, relPath);
  const raw = fs.readFileSync(fullPath, "utf8");
  const data = JSON.parse(raw);
  const prev = data.version;
  data.version = nextVersion;
  const trailingNewline = raw.endsWith("\n") ? "\n" : "";
  fs.writeFileSync(fullPath, `${JSON.stringify(data, null, 2)}${trailingNewline}`, "utf8");
  return prev;
}

function updateWorkspaceCargoVersion(relPath, nextVersion) {
  const fullPath = path.join(repoRoot, relPath);
  const raw = fs.readFileSync(fullPath, "utf8");
  const lines = raw.split(/\r?\n/);
  const eol = raw.includes("\r\n") ? "\r\n" : "\n";

  let inWorkspacePackage = false;
  let updated = false;
  let prev = null;

  for (let i = 0; i < lines.length; i += 1) {
    const trimmed = lines[i].trim();
    if (trimmed.startsWith("[") && trimmed.endsWith("]")) {
      inWorkspacePackage = trimmed === "[workspace.package]";
      continue;
    }
    if (inWorkspacePackage) {
      const match = lines[i].match(/^(\s*version\s*=\s*)"([^"]+)"(.*)$/);
      if (match) {
        prev = match[2];
        lines[i] = `${match[1]}"${nextVersion}"${match[3]}`;
        updated = true;
        break;
      }
    }
  }

  if (!updated) {
    throw new Error(`Could not find version field under [workspace.package] in ${relPath}`);
  }

  fs.writeFileSync(fullPath, lines.join(eol), "utf8");
  return prev;
}

function main() {
  const arg = process.argv[2];
  if (!arg || arg === "-h" || arg === "--help") {
    printHelp();
    process.exit(arg ? 0 : 1);
  }

  const version = arg.trim().replace(/^v/, "");
  if (!SEMVER_RE.test(version)) {
    throw new Error(`Invalid SemVer version "${arg}". Expected format like 0.2.0 or 0.2.0-beta.1.`);
  }

  const updates = [
    ["Cargo.toml", updateWorkspaceCargoVersion("Cargo.toml", version)],
    ["package.json", updateJsonVersion("package.json", version)],
    ["apps/desktop/package.json", updateJsonVersion("apps/desktop/package.json", version)],
    [
      "apps/desktop/src-tauri/tauri.conf.json",
      updateJsonVersion("apps/desktop/src-tauri/tauri.conf.json", version),
    ],
  ];

  console.log(`Updated Kitbar version to ${version}:`);
  for (const [file, prev] of updates) {
    console.log(`  - ${file}: ${prev} -> ${version}`);
  }

  console.log(`\nNext steps:
  git add Cargo.toml package.json apps/desktop/package.json apps/desktop/src-tauri/tauri.conf.json
  git commit -m "chore(release): v${version}"
  git tag v${version}
  git push origin main --tags`);
}

try {
  main();
} catch (err) {
  console.error(`[bump-version] Error: ${err instanceof Error ? err.message : String(err)}`);
  process.exit(1);
}
