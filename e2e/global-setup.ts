import { chromium, type FullConfig } from "@playwright/test";

import { E2E_PASSWORD, E2E_SETUP_CODE } from "./auth";
import { seedHousehold } from "./seed";

/** Complete the real setup screen, then seed a synthetic household. */
export default async function globalSetup(config: FullConfig) {
  const baseURL = config.projects[0]?.use.baseURL;
  if (!baseURL) {
    throw new Error("Playwright baseURL is required");
  }
  const browser = await chromium.launch();
  const page = await browser.newPage({ locale: "de-CH" });
  await page.goto(baseURL);
  await page.getByRole("heading", { name: "Haushalts-Passwort festlegen" }).waitFor();
  await page.locator("#setup-code").fill(E2E_SETUP_CODE);
  await page.locator("#setup-password").fill(E2E_PASSWORD);
  await page.locator("#setup-password-confirm").fill(E2E_PASSWORD);
  await page.getByRole("button", { name: "Passwort speichern" }).click();
  await page.getByRole("heading", { name: "Recovery-Key sichern" }).waitFor();
  const recoveryKey = (await page.locator("p.font-mono").innerText()).trim();
  if (!recoveryKey.includes("-")) {
    throw new Error("setup did not return a grouped recovery key");
  }
  await page.getByLabel("Ich habe den Recovery-Key sicher gespeichert").check();
  await page.getByRole("button", { name: "Weiter zum Buch" }).click();
  await page.getByText("Kinworth").waitFor();
  const cookies = await page.context().cookies();
  const cookieHeader = cookies.map((cookie) => `${cookie.name}=${cookie.value}`).join("; ");
  await seedHousehold(baseURL, cookieHeader);
  await page.context().storageState({ path: new URL("./storage-state.json", import.meta.url).pathname });
  await browser.close();
}
