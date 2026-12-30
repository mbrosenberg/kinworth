import { expect, test } from "@playwright/test";

import { E2E_PASSWORD } from "../auth";

test.describe("setup and login", () => {
  test.use({ storageState: { cookies: [], origins: [] } });

  test("logs in, locks the vault, and signs in again", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByRole("heading", { name: "Anmelden" })).toBeVisible();
    await page.locator("#home-username").fill("admin");
    await page.locator("#home-password").fill("wrong-password");
    await page.getByRole("button", { name: "Anmelden" }).click();
    await expect(page.getByRole("alert")).toBeVisible();

    await page.locator("#home-username").fill("admin");
    await page.locator("#home-password").fill(E2E_PASSWORD);
    await page.getByRole("button", { name: "Anmelden" }).click();
    await expect(page.getByText("NETTOVERMÖGEN", { exact: true })).toBeVisible();

    await page.getByRole("button", { name: "Profil" }).click();
    await page.getByRole("button", { name: "Tresor sperren", exact: true }).click();
    await expect(page.getByRole("heading", { name: "Kinworth entsperren" })).toBeVisible();

    await page.locator("#home-password").fill(E2E_PASSWORD);
    await page.getByRole("button", { name: "Anmelden" }).click();
    await expect(page.getByText("NETTOVERMÖGEN", { exact: true })).toBeVisible();
  });
});
