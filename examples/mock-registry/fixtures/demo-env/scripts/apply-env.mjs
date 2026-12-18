import fs from "node:fs";
import path from "node:path";

const dataDir = process.env.KITBAR_DATA_DIR || process.cwd();
fs.mkdirSync(dataDir, { recursive: true });
const outFile = path.join(dataDir, "env-ready.json");
const payload = {
  ready: true,
  teamEnv: process.env.TEAM_ENV || "unknown",
  caCert: process.env.NODE_EXTRA_CA_CERTS || "",
  updatedAt: new Date().toISOString(),
};
fs.writeFileSync(outFile, JSON.stringify(payload, null, 2));
console.log(`[demo-env] 研发底座初始化完成 -> ${outFile}`);
