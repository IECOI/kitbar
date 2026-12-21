import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, "..");

const baseConfigPath = path.join(repoRoot, "apps/desktop/src-tauri/tauri.conf.json");
const releaseConfigPath = path.join(repoRoot, "apps/desktop/src-tauri/tauri.release.conf.json");
const ciConfigPath = path.join(repoRoot, "apps/desktop/src-tauri/tauri.ci.conf.json");

function main() {
  const privateKey = (process.env.TAURI_SIGNING_PRIVATE_KEY ?? "").trim();
  if (!privateKey) {
    throw new Error(
      "Missing TAURI_SIGNING_PRIVATE_KEY environment variable. " +
        "Generate a keypair with `pnpm --filter @kitbar/desktop tauri signer generate -w ~/.tauri/kitbar.key` " +
        "and add the private key content to GitHub repository secret TAURI_SIGNING_PRIVATE_KEY.",
    );
  }

  const baseConfig = JSON.parse(fs.readFileSync(baseConfigPath, "utf8"));
  const releaseConfig = JSON.parse(fs.readFileSync(releaseConfigPath, "utf8"));

  const envPubkey = (process.env.TAURI_SIGNING_PUBLIC_KEY ?? "").trim();
  const basePubkey = String(baseConfig?.plugins?.updater?.pubkey ?? "").trim();
  const resolvedPubkey = envPubkey || basePubkey;

  if (!resolvedPubkey) {
    throw new Error(
      "Missing updater public key. Either set plugins.updater.pubkey in " +
        "apps/desktop/src-tauri/tauri.conf.json or provide TAURI_SIGNING_PUBLIC_KEY " +
        "in GitHub repository secrets/variables.",
    );
  }

  const ciConfig = {
    ...releaseConfig,
    plugins: {
      ...(releaseConfig.plugins ?? {}),
      updater: {
        ...(baseConfig?.plugins?.updater ?? {}),
        ...(releaseConfig?.plugins?.updater ?? {}),
        pubkey: resolvedPubkey,
      },
    },
  };

  fs.writeFileSync(ciConfigPath, `${JSON.stringify(ciConfig, null, 2)}\n`, "utf8");
  console.log(
    `[prepare-ci-config] Generated ${path.relative(repoRoot, ciConfigPath)} ` +
      `(pubkey source: ${envPubkey ? "TAURI_SIGNING_PUBLIC_KEY" : "tauri.conf.json"}).`,
  );
}

try {
  main();
} catch (err) {
  console.error(`[prepare-ci-config] Error: ${err instanceof Error ? err.message : String(err)}`);
  process.exit(1);
}
