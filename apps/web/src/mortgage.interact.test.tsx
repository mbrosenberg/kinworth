import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { act } from "react";
import { installTestDom } from "./installTestDom";

import { MortgageBoard } from "./components/MortgageBoard";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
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

describe("mortgage interactions", () => {
  it("remembers a typed price per person view and follows the maximum otherwise", async () => {
    const key = (scope: string) => `kinworth-mortgage-desired-price:${scope}`;
    const { host } = await renderClient(
      createElement(MortgageBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
    );
    Object.defineProperty(globalThis, "localStorage", { value: window.localStorage, configurable: true });
    const input = host.querySelector(`input[aria-label="${de.mortgage.desiredPrice}"]`) as HTMLInputElement | null;
    assert.ok(input);
    assert.equal(window.localStorage.getItem(key("all")), null);
    await act(async () => {
      setNativeValue(input, "750000");
    });
    assert.equal(window.localStorage.getItem(key("all")), "750000");
    assert.equal(window.localStorage.getItem(key("1")), null);
    await act(async () => {
      setNativeValue(input, "");
    });
    assert.equal(window.localStorage.getItem(key("all")), null);
  });

  it("checks today's purchase price, toggles pension sources, and edits assumptions", async () => {
    const { host } = await renderClient(
      createElement(MortgageBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
    );
    const householdPrice = host.textContent ?? "";
    assert.match(householdPrice, new RegExp(de.mortgage.maxPriceToday));
    assert.match(householdPrice, new RegExp(de.mortgage.desiredTitle));
    assert.match(householdPrice, /Tragbar|Knapp tragbar|Nicht tragbar/);

    const pillar3a = host.querySelector(`button[aria-label="${de.mortgage.pillar3a}"]`);
    assert.ok(pillar3a);
    assert.equal(pillar3a.getAttribute("aria-checked"), "true");
    await act(async () => {
      (pillar3a as HTMLButtonElement).click();
    });
    assert.equal(pillar3a.getAttribute("aria-checked"), "false");

    const pledge = [...host.querySelectorAll("button")].find((button) => button.textContent === de.mortgage.pledge);
    assert.ok(pledge);
    await act(async () => {
      pledge.click();
    });
    assert.equal(pledge.getAttribute("aria-pressed"), "true");

    const reserve = [...host.querySelectorAll("label")].find((label) =>
      (label.textContent ?? "").includes(de.mortgage.liquidityReserve),
    );
    const reserveInput = reserve?.querySelector("input");
    assert.ok(reserveInput);
    assert.equal(reserveInput.value, "0");
    await act(async () => {
      setNativeValue(reserveInput, "10000");
    });
    assert.equal(reserveInput.value, "10000");
    assert.match(host.textContent ?? "", new RegExp(de.mortgage.reset));

    const marketRate = [...host.querySelectorAll("label")].find((label) =>
      (label.textContent ?? "").includes(de.mortgage.marketRate),
    );
    const input = marketRate?.querySelector("input");
    assert.ok(input);
    await act(async () => {
      setNativeValue(input, "2.1");
    });
    assert.match(host.textContent ?? "", new RegExp(de.mortgage.reset));

    const reset = [...host.querySelectorAll("button")].find((button) => button.textContent === de.mortgage.reset);
    assert.ok(reset);
    await act(async () => {
      reset.click();
    });
    assert.equal(
      [...host.querySelectorAll("button")].some((button) => button.textContent === de.mortgage.reset),
      false,
    );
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
      cashAccount(FREE_ASSETS_ACCOUNT, 1, "180000", "free_assets"),
      cashAccount("Cash B", 2, "90000", "free_assets"),
      cashAccount("Joint Cash", 3, "20000", "free_assets"),
      cashAccount("Pillar 3a A", 1, "35000", "pillar3a"),
      cashAccount("Pension A", 1, "70000", "pillar2"),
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

function cashAccount(key: string, ownerId: number, amount: string, category: string) {
  return {
    key,
    kind: "cash" as const,
    name: key,
    cashBalanceChf: amount,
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
    cashTotalBase: amount,
    ownerId,
    category,
  };
}

function sampleCashflow(): CashflowView {
  const members = sampleDashboard().familyMembers;
  return {
    baseCurrency: "CHF",
    members,
    incomes: [],
    expenses: [],
    people: [person(1, "Person A", "140000"), person(2, "Person B", "90000")],
    householdBase: emptyTotals(),
    householdIncl: { ...emptyTotals(), annualGrossIncome: "230000" },
    categories: [],
    jointSplitBase: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    jointSplitIncl: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    missingFx: false,
  };
}

function person(memberId: number, name: string, annualGrossBase: string) {
  return {
    memberId,
    name,
    kind: "person",
    currency: "CHF",
    monthlyGross: "0",
    monthlyNet: "0",
    salaryMonths: 12,
    annualBonusGross: "0",
    annualBonusNet: "0",
    monthlyGrossBase: "0",
    monthlyNetBase: "0",
    annualBonusGrossBase: "0",
    annualBonusNetBase: "0",
    annualGrossBase,
    annualNetBase: "0",
    avgMonthlyNetBase: "0",
    deductionRatePct: "0",
    missingFx: false,
    hasIncome: true,
  };
}

function emptyTotals() {
  return {
    monthlyNetIncome: "0",
    monthlyExpenses: "0",
    monthlySurplus: "0",
    savingsRatePct: "0",
    annualGrossIncome: "0",
    annualNetIncome: "0",
    annualExpenses: "0",
    annualSavings: "0",
  };
}
