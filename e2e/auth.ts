import { expect, type APIRequestContext, type Page } from "@playwright/test";

/** Shared household password for the offline end-to-end suite. */
export const E2E_PASSWORD = "household-e2e-secret";

/** Setup code the suite gives the server through `KINWORTH_SETUP_CODE`. */
export const E2E_SETUP_CODE = "E2E-SETUP-CODE";

/** Sign in through the login card when a previous test locked the vault. */
export async function ensureLoggedIn(page: Page) {
  await page.goto("/");
  const unlock = page.getByRole("heading", { name: "Kinworth entsperren" });
  const signIn = page.getByRole("heading", { name: "Anmelden" });
  const wealth = page.getByText("NETTOVERMÖGEN", { exact: true });
  // The dashboard probes /api/health before it chooses a screen. isVisible()
  // returns immediately, so wait until either the login card or the book is up.
  await expect(unlock.or(signIn).or(wealth)).toBeVisible();
  if ((await unlock.isVisible()) || (await signIn.isVisible())) {
    const username = page.locator("#home-username");
    if (await username.isVisible()) {
      await username.fill("admin");
    }
    await page.locator("#home-password").fill(E2E_PASSWORD);
    await page.getByRole("button", { name: "Anmelden" }).click();
    await expect(wealth).toBeVisible();
  }
}

/** Sign in through the API when a previous test cleared the stored session. */
export async function ensureApiSession(request: APIRequestContext) {
  const health = await request.get("/api/health");
  const body = (await health.json()) as { authenticated?: boolean; state?: string };
  if (body.state === "locked" || body.authenticated !== true) {
    const login = await request.post("/api/auth/login", {
      data: { password: E2E_PASSWORD },
    });
    if (!login.ok()) {
      throw new Error(`e2e login failed: ${login.status()} ${await login.text()}`);
    }
  }
}
