import { expect, test } from "@playwright/test";
import { ensureLoggedIn } from "../auth";

interface Saving {
  name: string;
  amount: string;
  splits: { amount: string }[];
}

test("editing a shared saving in one person's view keeps the other share", async ({ page }) => {
  await ensureLoggedIn(page);
  await page.getByRole("group", { name: "Ansicht", exact: true }).getByRole("button", { name: "Geldfluss" }).click();
  const scope = page.getByRole("group", { name: "Personenansicht", exact: true }).first();
  await scope.getByRole("button", { name: "Person A" }).click();
  await page.getByRole("button", { name: /Sparen & Rücklagen \(/ }).click();
  await page.getByRole("row", { name: /Holiday fund/ }).getByRole("button", { name: "Bearbeiten" }).click();

  const form = page.locator("form").filter({ has: page.getByRole("button", { name: "Speichern" }) });
  await expect(form.getByLabel(/Person B/)).toHaveValue("300");
  await form.getByRole("button", { name: "Speichern" }).click();
  await expect(form).toHaveCount(0);

  const cashflow = (await (await page.request.get("/api/cashflow")).json()) as { savings: Saving[] };
  const saving = cashflow.savings.find((row) => row.name === "Holiday fund");
  expect(saving?.amount).toBe("600");
  expect(saving?.splits.map((split) => split.amount)).toEqual(["300", "300"]);
  await scope.getByRole("button", { name: "Alle" }).click();
});
