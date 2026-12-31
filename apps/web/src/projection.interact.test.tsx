import { renderClient, setNativeValue } from "./testRender";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { act } from "react";

import { ProjectionBoard } from "./components/ProjectionBoard";
import { de } from "./i18n/de";
import { pillar3aMaximum } from "./lib/pillar3a";
import { cashAccount, cashHeadline, salariedPerson, sampleCashflow, sampleDashboard } from "./testData";
import { FREE_ASSETS_ACCOUNT, type CashflowView, type Dashboard } from "./types";

describe("projection interactions", () => {
  it("edits the single calculator returns and resets", async () => {
    window.localStorage.removeItem("kinworth-projection-assumptions:all");
    const { host } = await renderClient(
      createElement(ProjectionBoard, { dashboard: testDashboard(), cashflow: testCashflow() }),
    );
    assert.match(host.textContent ?? "", new RegExp(de.projection.calculatorTitle));

    const investedInput = host.querySelector(
      `input[aria-label="${de.projection.investedTitle} ${de.projection.returnShort}"]`,
    ) as HTMLInputElement | null;
    assert.ok(investedInput);
    assert.equal(investedInput.value, "5");
    await act(async () => {
      setNativeValue(investedInput, "6.5");
    });
    assert.match(host.textContent ?? "", new RegExp(de.projection.reset));
    assert.doesNotMatch(host.textContent ?? "", /\bNaN\b/);

    const reset = [...host.querySelectorAll("button")].find((button) => button.textContent === de.projection.reset);
    assert.ok(reset);
    await act(async () => {
      reset.click();
    });
    assert.equal(
      [...host.querySelectorAll("button")].some((button) => button.textContent === de.projection.reset),
      false,
    );
    const restored = host.querySelector(
      `input[aria-label="${de.projection.investedTitle} ${de.projection.returnShort}"]`,
    ) as HTMLInputElement | null;
    assert.equal(restored?.value, "5");
  });

  it("selects the twenty-year quick horizon and updates the chart heading", async () => {
    window.localStorage.removeItem("kinworth-projection-assumptions:all");
    const { host } = await renderClient(
      createElement(ProjectionBoard, { dashboard: testDashboard(), cashflow: testCashflow() }),
    );
    for (const label of ["2J", "3J", "5J", "10J", "15J", "20J"]) {
      assert.equal(
        [...host.querySelectorAll("button")].some((button) => button.textContent === label),
        true,
      );
    }
    const twenty = [...host.querySelectorAll("button")].find((button) => button.textContent === "20J");
    assert.ok(twenty);
    await act(async () => {
      twenty.click();
    });
    await act(async () => undefined);
    assert.equal(twenty.getAttribute("aria-pressed"), "true");
    assert.match(host.textContent ?? "", new RegExp(de.projection.wealthInYears.replace("{years}", "20")));
    assert.match(host.textContent ?? "", /\+20 J/);
    assert.equal(
      [...host.querySelectorAll("button")].find((button) => button.textContent === "5J")?.getAttribute("aria-pressed"),
      "false",
    );
  });

  it("fills in the legal pillar 3a maximum for the people with an income", async () => {
    window.localStorage.removeItem("kinworth-projection-assumptions:all");
    const maximum = pillar3aMaximum(new Date().getFullYear());
    const cashflow = testCashflow();
    cashflow.people.push({ ...cashflow.people[0], memberId: 2, name: "Person B" });
    const { host } = await renderClient(createElement(ProjectionBoard, { dashboard: testDashboard(), cashflow }));
    const annual = host.querySelector("#projection-pillar3a-annual") as HTMLInputElement | null;
    assert.ok(annual);
    assert.equal(annual.value, "0");
    for (const count of [1, 2]) {
      const preset = [...host.querySelectorAll("button")].find((button) => button.textContent?.startsWith(`${count}× Max`));
      assert.ok(preset);
      await act(async () => {
        preset.click();
      });
      assert.equal(annual.value, String(maximum * count));
    }
    assert.doesNotMatch(host.textContent ?? "", /\bNaN\b/);
  });
});

function testDashboard(): Dashboard {
  return sampleDashboard({
    headline: cashHeadline("180000"),
    accounts: [cashAccount(FREE_ASSETS_ACCOUNT, 1, "180000", "free_assets")],
  });
}

function testCashflow(): CashflowView {
  const totals = {
    monthlyNetIncome: "8000",
    monthlyExpenses: "2500",
    monthlySurplus: "5500",
    savingsRatePct: "68.75",
    annualGrossIncome: "120000",
    annualNetIncome: "96000",
    annualExpenses: "30000",
    annualSavings: "66000",
  };
  return sampleCashflow({
    people: [salariedPerson(1, "Person A", "8000", "10000", { deductionRatePct: "20" })],
    householdBase: totals,
    householdIncl: totals,
  });
}
