import { expect, test, type Page } from "@playwright/test";

function collectPageErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on("pageerror", (error) => {
    errors.push(error.message);
  });
  page.on("console", (message) => {
    if (message.type() === "error") {
      errors.push(message.text());
    }
  });
  return errors;
}

test.describe("mortgage calculator", () => {
  test("opens the mortgage tab, switches person, and edits assumptions", async ({ page }) => {
    const errors = collectPageErrors(page);
    const { ensureLoggedIn } = await import("../auth");
    await ensureLoggedIn(page);

    const views = page.getByRole("group", { name: "Ansicht", exact: true });
    await views.getByRole("button", { name: "Hypothek" }).click();
    await expect(page.getByRole("heading", { name: "Hypothek", exact: true })).toBeVisible();
    await expect(page.getByText("Was ist heute möglich?").first()).toBeVisible();
    await expect(page.getByText("Max. Kaufpreis heute")).toBeVisible();
    await expect(page.getByText("Wunsch-Kaufpreis prüfen")).toBeVisible();
    await expect(page.getByText("Zielkaufpreis")).toHaveCount(0);
    await page.getByText("Annahmen anpassen").click();
    await expect(page.getByText("Max. Kaufpreis", { exact: true })).toBeVisible();
    await expect(page.getByText("Direktvergleich: Mit vs. ohne 2. Hypothek")).toHaveCount(0);
    const bodyText = await page.locator("body").innerText();
    expect(bodyText).not.toMatch(/\bNaN\b/);
    expect(bodyText).not.toMatch(/\bInfinity\b/);

    const scope = page.getByRole("group", { name: "Personenansicht", exact: true }).first();
    await scope.getByRole("button", { name: "Person A" }).click();
    await expect(scope.getByRole("button", { name: "Person A" })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByText("Gemeinsames Vermögen wird bei Einzelpersonen nicht eingerechnet.")).toBeVisible();

    await scope.getByRole("button", { name: "Alle" }).click();

    const pillar3a = page.getByRole("switch", { name: "Säule 3a" });
    await expect(pillar3a).toHaveAttribute("aria-checked", "true");
    await pillar3a.click();
    await expect(pillar3a).toHaveAttribute("aria-checked", "false");

    const pillar2 = page.getByRole("switch", { name: "Pensionskasse" });
    await pillar2.click();
    await expect(pillar2).toHaveAttribute("aria-checked", "false");
    await pillar2.click();
    await expect(pillar2).toHaveAttribute("aria-checked", "true");

    await page.getByRole("button", { name: "Verpfändung" }).click();
    await expect(page.getByRole("button", { name: "Verpfändung" })).toHaveAttribute("aria-pressed", "true");
    await page.getByRole("button", { name: "Vorbezug" }).click();
    await expect(page.getByRole("button", { name: "Vorbezug" })).toHaveAttribute("aria-pressed", "true");

    const liquidityReserve = page.getByLabel("Liquiditätsreserve (CHF)");
    await expect(liquidityReserve).toBeVisible();
    await expect(liquidityReserve).toHaveValue("0");
    await liquidityReserve.fill("10000");
    await expect(page.getByRole("button", { name: "Zurücksetzen" })).toBeVisible();
    await page.getByRole("button", { name: "Zurücksetzen" }).click();
    await expect(liquidityReserve).toHaveValue("0");
    await expect(page.getByRole("button", { name: "Zurücksetzen" })).toHaveCount(0);

    const marketRate = page.getByLabel("Marktzins (%)");
    await marketRate.fill("2.2");
    await expect(page.getByRole("button", { name: "Zurücksetzen" })).toBeVisible();
    await page.getByRole("button", { name: "Zurücksetzen" }).click();
    await expect(page.getByRole("button", { name: "Zurücksetzen" })).toHaveCount(0);

    expect(errors, errors.join("\n")).toEqual([]);
  });
});
