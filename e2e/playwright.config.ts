import { defineConfig, devices } from "@playwright/test";

const baseURL = process.env.KINWORTH_E2E_BASE_URL;
if (!baseURL) {
  throw new Error("KINWORTH_E2E_BASE_URL is required. Run npm test from e2e/.");
}

export default defineConfig({
  testDir: "./tests",
  globalSetup: "./global-setup.ts",
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 60_000,
  expect: { timeout: 10_000 },
  reporter: [["list"]],
  use: {
    baseURL,
    trace: "retain-on-failure",
    screenshot: "only-on-failure",
    locale: "de-CH",
    viewport: { width: 1280, height: 900 },
    storageState: "./storage-state.json",
  },
  projects: [
    {
      name: "chromium",
      use: { ...devices["Desktop Chrome"] },
    },
  ],
});
