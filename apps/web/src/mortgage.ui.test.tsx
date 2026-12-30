import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { MortgageBoard } from "./components/MortgageBoard";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type CashflowView, type Dashboard } from "./types";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

function inputValueAfterLabel(html: string, label: string): string | undefined {
  const start = html.indexOf(label);
  if (start < 0) {
    return undefined;
  }
  return html.slice(start).match(/<input[^>]*value="([^"]*)"/)?.[1];
}

describe("mortgage board", () => {
  it("renders the approved financing layout from household wealth and income", () => {
    const html = render(createElement(MortgageBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }));
    assert.equal(html.includes(de.mortgage.title), true);
    assert.equal(html.includes(de.mortgage.subtitle), true);
    assert.equal(html.includes(de.mortgage.todayTitle), true);
    assert.equal(html.includes(de.mortgage.maxPriceToday), true);
    assert.equal(html.includes(de.mortgage.desiredTitle), true);
    assert.equal(html.includes(de.mortgage.financingTitle), true);
    assert.equal(html.includes(de.mortgage.adjustAssumptions), true);
    assert.doesNotMatch(html, /Person A/);
    assert.doesNotMatch(html, /Person B/);
    assert.equal(html.includes(de.mortgage.firstOnlyRef), true);
    assert.equal(html.includes(de.mortgage.fromWealth), true);
    assert.equal(html.includes(de.mortgage.sideCosts), true);
    assert.equal(html.includes(de.mortgage.liquidityReserve), true);
    assert.equal(html.includes(de.mortgage.withdrawalTax), true);
    assert.match(html, /CHF/);
    assert.doesNotMatch(html, /NaN/);
    assert.doesNotMatch(html, /Infinity/);
  });

  it("shows a zero liquidity reserve by default", () => {
    const html = render(createElement(MortgageBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }));
    assert.equal(inputValueAfterLabel(html, de.mortgage.liquidityReserve), "0");
  });

  it("shows a zero purchase price and a hint when income is missing", () => {
    const html = render(createElement(MortgageBoard, { dashboard: sampleDashboard(), cashflow: null }));
    assert.equal(html.includes(de.mortgage.missingIncome), true);
    assert.match(html, /CHF 0\.00/);
    assert.doesNotMatch(html, /NaN/);
  });
});

function sampleDashboard(): Dashboard {
  return {
    scope: null,
    headline: {
      cashBalanceChf: "200000",
      investedCost: "0",
      cashPlusCost: "200000",
      marketValue: "0",
      unrealizedPnl: "0",
      portfolioValue: "200000",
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
      cashTotalBase: "200000",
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
        cashBalanceChf: "200000",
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
        cashTotalBase: "200000",
        ownerId: 1,
        category: "free_assets",
      },
      {
        key: PILLAR_3A_ACCOUNT,
        kind: "cash",
        name: "Pillar 3a A",
        cashBalanceChf: "40000",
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
        cashTotalBase: "40000",
        ownerId: 1,
        category: "pillar3a",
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
        salaryMonths: 13,
        annualBonusGross: "0",
        annualBonusNet: "0",
        monthlyGrossBase: "10000",
        monthlyNetBase: "8000",
        annualBonusGrossBase: "0",
        annualBonusNetBase: "0",
        annualGrossBase: "130000",
        annualNetBase: "104000",
        avgMonthlyNetBase: "8666.67",
        deductionRatePct: "20",
        missingFx: false,
        hasIncome: true,
      },
    ],
    householdBase: emptyTotals(),
    householdIncl: { ...emptyTotals(), annualGrossIncome: "130000" },
    categories: [],
    jointSplitBase: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    jointSplitIncl: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    missingFx: false,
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
