import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { act } from "react";
import { installTestDom } from "./installTestDom";

import { ProjectionBoard } from "./components/ProjectionBoard";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { pillar3aMaximum } from "./lib/pillar3a";
import { ThemeProvider } from "./theme";
import { FREE_ASSETS_ACCOUNT, type CashflowView, type Dashboard } from "./types";

async function renderClient(node: ReturnType<typeof createElement>) {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
  });
  return { host, root };
}

function setNativeValue(element: HTMLInputElement, value: string) {
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  const tracker = (element as unknown as { _valueTracker?: { setValue: (next: string) => void } })._valueTracker;
  tracker?.setValue(element.value);
  setter?.call(element, value);
  element.dispatchEvent(new window.InputEvent("input", { bubbles: true, data: value, inputType: "insertText" }));
  element.dispatchEvent(new window.Event("change", { bubbles: true }));
}

describe("projection interactions", () => {
  it("edits the single calculator returns and resets", async () => {
    window.localStorage.removeItem("kinworth-projection-assumptions:all");
    const { host } = await renderClient(
      createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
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
      createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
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
    const cashflow = sampleCashflow();
    cashflow.people.push({ ...cashflow.people[0], memberId: 2, name: "Person B" });
    const { host } = await renderClient(createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow }));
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

function sampleDashboard(): Dashboard {
  return {
    scope: null,
    headline: {
      cashBalanceChf: "180000",
      investedCost: "0",
      cashPlusCost: "180000",
      marketValue: "0",
      unrealizedPnl: "0",
      portfolioValue: "180000",
      realizedPnl: "0",
      dividends: "0",
      interest: "0",
      buys: "0",
      sells: "0",
      transactionCount: 0,
      fxCount: 0,
      pricesComplete: true,
      figuresIncomplete: false,
      baseCurrency: "CHF",
      cashLines: [],
      cashTotalBase: "180000",
      pricesAsOf: null,
      fxAsOf: null,
      missingFx: false,
      manualAssetsTotal: "0",
      liabilitiesTotal: "0",
    },
    accounts: [
      {
        key: FREE_ASSETS_ACCOUNT,
        kind: "cash",
        name: "Cash A",
        cashBalanceChf: "180000",
        cashUpdatedAt: null,
        investedCost: "0",
        marketValue: null,
        unrealizedPnl: "0",
        realizedPnl: "0",
        dividends: "0",
        interest: "0",
        transactionCount: 0,
        pricesComplete: true,
        cashLines: [],
        cashTotalBase: "180000",
        ownerId: 1,
        category: "free_assets",
      },
    ],
    holdings: [],
    crypto: [],
    manuals: [],
    familyMembers: [
      { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
      { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
      { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
    ],
    owners: [],
    unpricedOpenCount: 0,
    hasTransactions: false,
  };
}

function sampleCashflow(): CashflowView {
  return {
    baseCurrency: "CHF",
    members: sampleDashboard().familyMembers,
    incomes: [],
    expenses: [],
    people: [
      {
        memberId: 1,
        name: "Person A",
        kind: "person",
        currency: "CHF",
        monthlyGross: "10000",
        monthlyNet: "8000",
        salaryMonths: 12,
        annualBonusGross: "0",
        annualBonusNet: "0",
        monthlyGrossBase: "10000",
        monthlyNetBase: "8000",
        annualBonusGrossBase: "0",
        annualBonusNetBase: "0",
        annualGrossBase: "120000",
        annualNetBase: "96000",
        avgMonthlyNetBase: "8000",
        deductionRatePct: "20",
        missingFx: false,
        hasIncome: true,
      },
    ],
    householdBase: {
      monthlyNetIncome: "8000",
      monthlyExpenses: "2500",
      monthlySurplus: "5500",
      savingsRatePct: "68.75",
      annualGrossIncome: "120000",
      annualNetIncome: "96000",
      annualExpenses: "30000",
      annualSavings: "66000",
    },
    householdIncl: {
      monthlyNetIncome: "8000",
      monthlyExpenses: "2500",
      monthlySurplus: "5500",
      savingsRatePct: "68.75",
      annualGrossIncome: "120000",
      annualNetIncome: "96000",
      annualExpenses: "30000",
      annualSavings: "66000",
    },
    categories: [],
    jointSplitBase: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    jointSplitIncl: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    missingFx: false,
  };
}
