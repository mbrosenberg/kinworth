import { expect, test } from "@playwright/test";

import { E2E_PASSWORD } from "../auth";

test.describe("single sign-on settings", () => {
  test.use({ storageState: { cookies: [], origins: [] } });

  test("shows the button after the provider is saved, and hides it after removal", async ({ page }) => {
    const signIn = async () => {
      await page.locator("#home-username").fill("admin");
      await page.locator("#home-password").fill(E2E_PASSWORD);
      await page.getByRole("button", { name: "Anmelden", exact: true }).click();
      await expect(page.getByRole("button", { name: "Profil" })).toBeVisible();
    };
    const openSettings = async () => {
      await page.getByRole("button", { name: "Einstellungen", exact: true }).first().click();
      await page.getByRole("button", { name: "SSO / OIDC" }).click();
    };
    const signOut = async () => {
      await page.getByRole("button", { name: "Profil" }).click();
      await page.getByRole("button", { name: "Abmelden", exact: true }).click();
      await expect(page.locator("#home-password")).toBeVisible();
    };
    const ssoButton = page.getByRole("button", { name: /Example IdP/ });

    await page.goto("/");
    await signIn();
    await openSettings();
    await page.locator("#sso-issuer").fill("https://idp.example.com");
    await page.locator("#sso-client-id").fill("kinworth");
    await page.locator("#sso-client-secret").fill("client-secret");
    await page.locator("#oidc-provider").fill("Example IdP");
    await page.getByRole("button", { name: "Speichern", exact: true }).click();
    await expect(page.getByRole("alert")).toContainText("mindestens eine Gruppe");

    await page.locator("#sso-admin-groups").fill("kinworth-admins");
    await page.locator("#sso-member-groups").fill("kinworth-users");
    await page.getByRole("button", { name: "Speichern", exact: true }).click();
    await expect(page.getByRole("button", { name: "Provider entfernen" })).toBeVisible();
    await expect(page.getByRole("alert")).toHaveCount(0);

    // No reload in between: the card has to know about the new provider.
    await signOut();
    await expect(ssoButton).toBeVisible();

    await signIn();
    await openSettings();
    await expect(page.locator("#sso-member-groups")).toHaveValue("kinworth-users");
    await expect(page.locator("#sso-client-secret")).toHaveValue("");
    page.once("dialog", (dialog) => void dialog.accept());
    await page.getByRole("button", { name: "Provider entfernen" }).click();
    await expect(page.locator("#sso-issuer")).toHaveValue("");
    await signOut();
    await expect(ssoButton).toHaveCount(0);
  });
});
