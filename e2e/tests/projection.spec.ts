import { expect, test } from "@playwright/test";

function collectPageErrors(page: import("@playwright/test").Page): string[] {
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

test.describe("planning projection", () => {
  test("opens the planning tab, edits the calculator, and keeps return fields numeric", async ({ page }) => {
    // The pillar 3a maximum depends on the calendar year.
    await page.clock.setFixedTime(new Date("2026-06-15T10:00:00Z"));
    const errors = collectPageErrors(page);
    const { ensureLoggedIn } = await import("../auth");
    await ensureLoggedIn(page);

    const views = page.getByRole("group", { name: "Ansicht", exact: true });
    await views.getByRole("button", { name: "Planung" }).click();
    await page.getByRole("button", { name: "Zinseszins", exact: true }).click();
    await expect(page.getByRole("heading", { name: "Planung", exact: true })).toBeVisible();
    await expect(page.getByText("Ein Zinseszins-Rechner für unser Vermögen.")).toBeVisible();
    await expect(page.getByText("Sparplan & Zinseszins")).toBeVisible();
    await expect(page.getByText("CHF / Jahr").first()).toBeVisible();
    await expect(page.getByRole("button", { name: "1× Max (7'258)" })).toBeVisible();
    await expect(page.getByRole("button", { name: "2× Max (14'516)" })).toBeVisible();
    await page.getByRole("button", { name: "1× Max (7'258)" }).click();
    await expect(page.locator("#projection-pillar3a-annual")).toHaveValue("7258");
    await expect(page.getByText("≈ CHF 604.83 / Mt.").first()).toBeVisible();
    await page.getByRole("button", { name: "2× Max (14'516)" }).click();
    await expect(page.locator("#projection-pillar3a-annual")).toHaveValue("14516");
    await expect(page.getByText("≈ CHF 1'209.67 / Mt.").first()).toBeVisible();
    const details = page.locator("details").filter({ hasText: "Jahres-Details" });
    if ((await details.getAttribute("open")) === null) {
      await details.locator("summary").click();
    }
    await expect(page.getByText("Stellschrauben")).toHaveCount(0);
    await expect(page.getByText("Hypothek öffnen")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "4 %" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "6 %" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "8 %" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "10 %" })).toHaveCount(0);

    const bodyText = await page.locator("body").innerText();
    expect(bodyText).not.toMatch(/\bNaN\b/);
    expect(bodyText).not.toMatch(/\bInfinity\b/);

    const scope = page.getByRole("group", { name: "Personenansicht", exact: true }).first();
    await scope.getByRole("button", { name: "Person A" }).click();
    await expect(scope.getByRole("button", { name: "Person A" })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByText("Gemeinsames Vermögen wird bei Einzelpersonen nicht eingerechnet.")).toBeVisible();
    await scope.getByRole("button", { name: "Alle" }).click();

    const investedReturn = page.getByLabel("Freie Anlagen Rendite");
    await expect(investedReturn).toHaveValue("5");
    await investedReturn.fill("6.5");
    await expect(page.getByRole("button", { name: "Zurücksetzen" })).toBeVisible();

    await expect(page.getByLabel("Ziel-Kaufpreis")).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Real", exact: true })).toHaveCount(0);

    const horizon = page.getByRole("group", { name: "Horizont", exact: true });
    await expect(horizon.getByRole("button", { name: "2J", exact: true })).toBeVisible();
    await expect(horizon.getByRole("button", { name: "3J", exact: true })).toBeVisible();
    await expect(horizon.getByRole("button", { name: "5J", exact: true })).toBeVisible();
    await expect(horizon.getByRole("button", { name: "10J", exact: true })).toBeVisible();
    await expect(horizon.getByRole("button", { name: "15J", exact: true })).toBeVisible();
    await expect(horizon.getByRole("button", { name: "20J", exact: true })).toBeVisible();
    await horizon.getByRole("button", { name: "20J", exact: true }).click();
    await expect(horizon.getByRole("button", { name: "20J", exact: true })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByText("Vermögen in 20 Jahren")).toBeVisible();
    const details20 = page.locator("details").filter({ hasText: "Jahres-Details (Jahr 1–20)" });
    if ((await details20.getAttribute("open")) === null) {
      await details20.locator("summary").click();
    }
    await expect(page.getByRole("cell", { name: "+20 J" })).toBeVisible();

    await page.getByRole("button", { name: "Zurücksetzen" }).click();
    await expect(investedReturn).toHaveValue("5");
    await expect(page.locator("#projection-pillar3a-annual")).toHaveValue("0");
    await expect(page.getByRole("button", { name: "Zurücksetzen" })).toHaveCount(0);
    await expect(horizon.getByRole("button", { name: "5J", exact: true })).toHaveAttribute("aria-pressed", "true");
    await expect(page.getByText("Vermögen in 5 Jahren")).toBeVisible();

    expect(errors, errors.join("\n")).toEqual([]);
  });
});
