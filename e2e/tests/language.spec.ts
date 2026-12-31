import { expect, test, type Browser } from "@playwright/test";

import { E2E_PASSWORD } from "../auth";

/** Sign in with a browser that prefers English. */
async function signInInEnglish(browser: Browser) {
  const context = await browser.newContext({
    locale: "en-GB",
    storageState: { cookies: [], origins: [] },
  });
  const page = await context.newPage();
  await page.goto("/");
  await expect(page.locator("html")).toHaveAttribute("lang", "en");
  await page.locator("#home-username").fill("admin");
  await page.locator("#home-password").fill(E2E_PASSWORD);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByText("NET WORTH", { exact: true })).toBeVisible();
  return page;
}

test.describe("interface language", () => {
  test("follows the browser, switches at once, and remembers the choice", async ({ browser }) => {
    const page = await signInInEnglish(browser);
    await page.getByRole("button", { name: "Profile" }).click();
    await page.getByRole("button", { name: "Deutsch" }).click();
    await expect(page.locator("html")).toHaveAttribute("lang", "de");
    await expect(page.getByText("NETTOVERMÖGEN", { exact: true })).toBeVisible();
    await page.reload();
    await expect(page.getByText("NETTOVERMÖGEN", { exact: true })).toBeVisible();
    await page.context().close();
  });

  test("shows every view in English", async ({ browser }) => {
    const page = await signInInEnglish(browser);
    const views = page.getByRole("group", { name: "View", exact: true });
    for (const [name, heading] of [
      ["Cash flow", "Cash flow"],
      ["Mortgage", "What can you afford?"],
      ["Planning", "Goals and pension"],
    ]) {
      await views.getByRole("button", { name }).click();
      await expect(page.getByRole("heading", { name: heading, exact: true })).toBeVisible();
      expect(await page.locator("body").innerText()).not.toMatch(/Säule|Vermögen|Hypothek|Geldfluss/);
    }
    await page.context().close();
  });
});
