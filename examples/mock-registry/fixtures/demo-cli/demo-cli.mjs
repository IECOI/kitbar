#!/usr/bin/env node
const version = process.env.DEMO_CLI_VERSION || "1.0.0";
const teamEnv = process.env.TEAM_ENV || "unset";
const caCert = process.env.NODE_EXTRA_CA_CERTS || "unset";
const cmd = process.argv[2] || "info";

if (cmd === "--version" || cmd === "-v") {
  console.log(`demo-cli v${version}`);
} else {
  console.log(`demo-cli v${version} | TEAM_ENV=${teamEnv} | CA=${caCert}`);
}
