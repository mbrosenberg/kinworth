import { expect, test, type Page } from "@playwright/test";

const RANGE_LABELS = ["1M", "3M", "6M", "YTD", "1J", "Max"] as const;
const RANGE_KEYS: Record<(typeof RANGE_LABELS)[number], string> = {
  "1M": "1M",
  "3M": "3M",
  "6M": "6M",
  YTD: "YTD",
  "1J": "1Y",
  Max: "MAX",
};

function parseSwiss(text: string): number {
  const match = text.replace(/\u00a0/g, " ").match(/-?\d{1,3}(?:'\d{3})*(?:\.\d+)?|-?\d+(?:\.\d+)?/);
  if (!match) {
    throw new Error(`no Swiss number in: ${text}`);
  }
  return Number(match[0].replace(/'/g, ""));
}

async function kpiValue(page: Page, label: string): Promise<string> {
  const article = page.locator("article").filter({ hasText: label }).first();
  if (await article.count()) {
    return (await article.innerText()).trim();
  }
  const block = page.locator("p").filter({ hasText: new RegExp(`^${label}$`) }).first().locator("xpath=..");
  return (await block.innerText()).trim();
}

async function isolateNetwork(page: Page) {
  await page.route("**/*", async (route) => {
    const url = new URL(route.request().url());
    if (url.hostname !== "127.0.0.1" && url.hostname !== "localhost") {
      await route.abort();
      return;
    }
    // Historical quote refresh needs the public internet. Serve the cached series instead.
    if (url.pathname === "/api/history/depots/refresh") {
      const cached = new URL(url);
      cached.pathname = "/api/history/depots";
      const response = await route.fetch({ url: cached.toString(), method: "GET" });
      await route.fulfill({ response });
      return;
    }
    await route.continue();
  });
}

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

test.describe("dashboard smoke", () => {
  test("covers navigation, formatting, depot ranges, cash flow, and expense entry", async ({ page }) => {
    const errors = collectPageErrors(page);
    await isolateNetwork(page);
    const { ensureLoggedIn } = await import("../auth");
    await ensureLoggedIn(page);
    await expect(page.getByText("Kinworth")).toBeVisible();
    await expect(page.getByText("NETTOVERMÖGEN", { exact: true })).toBeVisible();

    const views = page.getByRole("group", { name: "Ansicht", exact: true });
    await expect(views.getByRole("button")).toHaveCount(5);
    await expect(views.getByRole("button", { name: "Vermögen" })).toBeVisible();
    await expect(views.getByRole("button", { name: "Geldfluss" })).toBeVisible();
    await expect(views.getByRole("button", { name: "Hypothek" })).toBeVisible();
    await expect(views.getByRole("button", { name: "Planung" })).toBeVisible();
    await expect(views.getByRole("button", { name: "Einstellungen" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Verlauf", exact: true })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Positionen", exact: true })).toHaveCount(0);

    const wealthText = await page.locator("body").innerText();
    expect(wealthText).toMatch(/CHF\s+\d{1,3}'\d{3}/);
    expect(wealthText).not.toMatch(/\d{1,3},\d{3}\.\d{2}/);

    await page.getByRole("button", { name: /Positionen/ }).click();
    await expect(page.getByRole("heading", { name: "Positionen" })).toBeVisible();
    await page.getByRole("button", { name: "Suchen" }).click();
    await expect(page.getByPlaceholder("Name, ISIN oder Ticker")).toBeVisible();
    await page.getByPlaceholder("Name, ISIN oder Ticker").fill("IE00SYNTH001");
    await page.getByRole("button", { name: /Sample Equity ETF/ }).click();
    await expect(page.getByText("IE00SYNTH001")).toBeVisible();
    await page.getByRole("button", { name: "← Vermögen" }).click();
    await expect(page.getByText("NETTOVERMÖGEN", { exact: true })).toBeVisible();

    await page.getByRole("button", { name: /Verlauf & Monats-Update/ }).click();
    const depotSeries = page.getByRole("button", { name: "Depot-Verlauf" });
    if (await depotSeries.isVisible()) {
      await depotSeries.click();
    }
    await expect(page.getByRole("heading", { name: "Depot-Verlauf" })).toBeVisible();
    await expect(page.locator("[data-depot-range]")).toBeVisible();

    const { ensureApiSession } = await import("../auth");
    await ensureApiSession(page.request);
    const members = (await (await page.request.get("/api/family-members")).json()) as Array<{
      id: number;
      name: string;
    }>;
    const personAId = members.find((member) => member.name === "Person A")?.id;
    const personBId = members.find((member) => member.name === "Person B")?.id;
    expect(personAId && personBId).toBeTruthy();

    const haushaltMarket = parseSwiss(await kpiValue(page, "Marktwert"));
    await page.getByRole("group", { name: "Personenansicht", exact: true }).getByRole("button", { name: "Person A" }).click();
    await expect(page.locator(`[data-depot-owner='${personAId}']`)).toBeVisible();
    const personAMarket = parseSwiss(await kpiValue(page, "Marktwert"));
    await page.getByRole("group", { name: "Personenansicht", exact: true }).getByRole("button", { name: "Person B" }).click();
    await expect(page.locator(`[data-depot-owner='${personBId}']`)).toBeVisible();
    const personBMarket = parseSwiss(await kpiValue(page, "Marktwert"));
    expect(haushaltMarket).toBeCloseTo(personAMarket + personBMarket, 2);
    await page.getByRole("group", { name: "Personenansicht", exact: true }).getByRole("button", { name: "Alle" }).click();
    await expect(page.locator("[data-depot-owner='']")).toBeVisible();

    const rangeGroup = page.getByRole("group", { name: "Zeitraum", exact: true }).last();
    for (const label of RANGE_LABELS) {
      await rangeGroup.getByRole("button", { name: label, exact: true }).click();
      await expect(rangeGroup.getByRole("button", { name: label, exact: true })).toHaveAttribute(
        "aria-pressed",
        "true",
      );
      await expect(page.locator("[data-depot-range]")).toHaveAttribute("data-depot-range", RANGE_KEYS[label]);
      if (label === "Max") {
        await expect(page.getByText("Gewinn gegenüber investiertem Kapital (ohne Einzahlungen)")).toBeVisible();
      } else {
        await expect(page.getByText("Gewinn im Zeitraum (ohne Einzahlungen)")).toBeVisible();
      }
    }

    await views.getByRole("button", { name: "Geldfluss" }).click();
    await expect(page.getByRole("heading", { name: "Geldfluss" })).toBeVisible();
    await expect(page.getByRole("button", { name: "Monat" })).toHaveAttribute("aria-pressed", "true");
    const monthlyIncome = parseSwiss(await kpiValue(page, "Einnahmen"));
    expect(monthlyIncome).toBe(11500);
    await expect(page.getByText(/Spesen\/Mt/)).toBeVisible();
    await expect(page.getByText(/Spesen\/Jahr/)).toHaveCount(0);
    await expect(page.getByText(/am Jahresende/)).toHaveCount(0);
    await expect(page.getByText(/13\. Lohn/)).toHaveCount(0);
    await expect(page.getByText(/Bonus/)).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Basis" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Inkl. 13. & Bonus" })).toHaveCount(0);
    await expect(page.getByRole("heading", { name: "Nach Person" })).toBeVisible();
    await expect(page.getByRole("table").filter({ hasText: "Haushalt" }).getByText("Gemeinsam")).toHaveCount(0);
    await expect(page.getByText("Inkl. 50 % Gemeinsam")).toHaveCount(0);
    expect(await page.locator("body").innerText()).toMatch(/\d{1,3}'\d{3}/);

    await page.getByRole("button", { name: /Einnahmen pro Person/ }).click();
    await expect(page.getByText(/am Jahresende/)).toHaveCount(0);
    await expect(page.getByText(/13\. Lohn/)).toHaveCount(0);
    await expect(page.getByText(/Bonus/)).toHaveCount(0);
    await page.getByRole("button", { name: /Ausgaben \(/ }).click();

    await page.getByRole("button", { name: "Jahr" }).click();
    await expect(page.getByRole("button", { name: "Jahr" })).toHaveAttribute("aria-pressed", "true");
    const annualIncome = parseSwiss(await kpiValue(page, "Einnahmen"));
    expect(annualIncome).toBe(148000);
    expect(annualIncome).toBeGreaterThan(monthlyIncome * 12);
    await expect(page.getByText(/Spesen\/Jahr/)).toBeVisible();
    await expect(page.getByText(/Spesen\/Mt/)).toHaveCount(0);
    await expect(page.getByText("inkl. CHF 10'000.00 13. Lohn & Bonus am Jahresende")).toBeVisible();
    await page.getByRole("button", { name: /Einnahmen pro Person/ }).click();
    await expect(page.getByText("+ CHF 8'800.00 am Jahresende")).toHaveCount(2);
    await expect(page.getByText("+ CHF 1'200.00 am Jahresende")).toHaveCount(2);
    await page.getByRole("button", { name: "Monat" }).click();
    await expect(page.getByText(/am Jahresende/)).toHaveCount(0);
    await page.getByRole("button", { name: /Ausgaben \(/ }).click();

    await expect(page.getByRole("button", { name: "+", exact: true })).toHaveCount(0);
    await page.getByRole("button", { name: "+ Ausgabe" }).first().click();
    const form = page.locator("form").filter({ has: page.getByRole("button", { name: "Speichern" }) });
    await expect(form).toBeVisible();
    await form.getByRole("button", { name: "Speichern" }).click();
    await expect(page.getByText("Geben Sie Name, Kategorie, Frequenz und einen Betrag grösser als null ein.")).toBeVisible();

    await form.getByLabel("Bezeichnung").fill("Market run");
    await form.getByLabel("Kategorie").selectOption("__new__");
    await form.getByLabel("Name").fill("Pets");
    await form.getByRole("button", { name: "Kategorie anlegen" }).click();
    await expect(form.getByLabel("Kategorie")).not.toHaveValue("__new__");
    await form.getByLabel("Betrag CHF").fill("125.50");
    await form.getByRole("button", { name: "Speichern" }).click();
    await expect(page.getByRole("cell", { name: "Market run" })).toBeVisible();
    await expect(page.getByText("eigene").first()).toBeVisible();

    await page.getByRole("row", { name: /Market run/ }).getByRole("button", { name: "Bearbeiten" }).click();
    const editForm = page.locator("form").filter({ has: page.getByRole("button", { name: "Speichern" }) });
    await editForm.getByLabel("Kategorie").selectOption("groceries");
    await editForm.getByRole("button", { name: "Speichern" }).click();
    await expect(page.getByRole("cell", { name: "Market run" })).toBeVisible();

    const search = page.locator("#expense-filter");
    await search.fill("Lebensmittel");
    await expect(page.getByRole("cell", { name: "Market run" })).toBeVisible();
    await expect(page.getByRole("cell", { name: "Household rent" })).toHaveCount(0);
    await search.fill("Market run");
    await expect(page.getByRole("cell", { name: "Market run" })).toBeVisible();
    await expect(page.getByRole("cell", { name: "Transit pass" })).toHaveCount(0);
    await search.fill("");
    await expect(page.getByRole("cell", { name: "Household rent" })).toBeVisible();

    await page.getByRole("button", { name: "+ Sparen / Rücklage" }).click();
    const savingForm = page.locator("form").filter({ has: page.getByRole("button", { name: "Speichern" }) });
    await savingForm.getByLabel("Bezeichnung").fill("Cash buffer");
    await savingForm.getByLabel("Betrag CHF").fill("250");
    await savingForm.getByRole("button", { name: "Speichern" }).click();
    await page.getByRole("button", { name: /Sparen & Rücklagen \(/ }).click();
    await expect(page.getByRole("cell", { name: "Cash buffer" })).toBeVisible();
    await expect(page.getByRole("cell", { name: "ETF plan" })).toBeVisible();

    await page.getByRole("button", { name: "+ Einnahme" }).click();
    const incomeForm = page.locator("form").filter({ has: page.getByRole("button", { name: "Speichern" }) });
    await expect(incomeForm.getByText(/Jahresende \(Nov\.\/Dez\.\)/)).toBeVisible();
    await incomeForm.getByLabel("Spesen (monatlich)").fill("180");
    await incomeForm.getByRole("button", { name: "Speichern" }).click();
    await expect(page.getByText(/Spesen\/Mt/)).toBeVisible();

    expect(errors, errors.join("\n")).toEqual([]);
  });
});
