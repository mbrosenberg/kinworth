#!/usr/bin/env node
/** Start the compiled server on a temp ledger, seed a synthetic household, then run Playwright. */

import { spawn } from "node:child_process";
import { mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { E2E_SETUP_CODE } from "./auth.ts";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const serverBin = process.env.KINWORTH_SERVER_BIN ?? join(root, "target/release/kinworth-server");
const staticDir = process.env.KINWORTH_STATIC_DIR ?? join(root, "apps/web/dist");

function freePort() {
  return new Promise((resolvePort, reject) => {
    const server = createServer();
    server.listen(0, "127.0.0.1", () => {
      const address = server.address();
      if (!address || typeof address === "string") {
        server.close();
        reject(new Error("could not allocate a free localhost port"));
        return;
      }
      const { port } = address;
      server.close((error) => (error ? reject(error) : resolvePort(port)));
    });
    server.on("error", reject);
  });
}

async function waitForHealth(baseURL, timeoutMs = 20_000) {
  const deadline = Date.now() + timeoutMs;
  let lastError = "server did not start";
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${baseURL}/api/health`);
      if (response.ok) {
        return;
      }
      lastError = `health status ${response.status}`;
    } catch (error) {
      lastError = error instanceof Error ? error.message : String(error);
    }
    await new Promise((resolveWait) => setTimeout(resolveWait, 150));
  }
  throw new Error(`kinworth-server was not healthy: ${lastError}`);
}

function runPlaywright(env) {
  return new Promise((resolveCode, reject) => {
    const child = spawn("npx", ["playwright", "test"], {
      cwd: dirname(fileURLToPath(import.meta.url)),
      env,
      stdio: "inherit",
    });
    child.on("error", reject);
    child.on("exit", (code) => resolveCode(code ?? 1));
  });
}

const workDir = await mkdtemp(join(tmpdir(), "kinworth-e2e-"));
const dbPath = join(workDir, "ledger.db");
const port = await freePort();
const baseURL = `http://127.0.0.1:${port}`;

const server = spawn(
  serverBin,
  ["--db-path", dbPath, "--bind", `127.0.0.1:${port}`, "--static-dir", staticDir],
  {
    cwd: root,
    env: {
      ...process.env,
      KINWORTH_SETUP_CODE: E2E_SETUP_CODE,
      KINWORTH_SNAPSHOT_ENABLED: "false",
      KINWORTH_REFRESH_INTERVAL_HOURS: "0",
    },
    stdio: ["ignore", "pipe", "pipe"],
  },
);

let serverOutput = "";
server.stdout.on("data", (chunk) => {
  serverOutput += chunk.toString();
});
server.stderr.on("data", (chunk) => {
  serverOutput += chunk.toString();
});

let exitCode = 1;
try {
  await waitForHealth(baseURL);
  exitCode = await runPlaywright({
    ...process.env,
    KINWORTH_E2E_BASE_URL: baseURL,
  });
} catch (error) {
  console.error(error);
  if (serverOutput.trim()) {
    console.error(serverOutput);
  }
  exitCode = 1;
} finally {
  server.kill("SIGTERM");
  await new Promise((resolveWait) => {
    const timer = setTimeout(() => {
      server.kill("SIGKILL");
      resolveWait(undefined);
    }, 3_000);
    server.on("exit", () => {
      clearTimeout(timer);
      resolveWait(undefined);
    });
  });
  await rm(workDir, { recursive: true, force: true });
}

process.exit(exitCode);
