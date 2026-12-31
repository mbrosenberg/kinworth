import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";

import { MortgageBoard } from "./components/MortgageBoard";
import { de } from "./i18n/de";
import {
  cashAccount,
  cashHeadline,
  emptyTotals,
  salariedPerson,
  sampleCashflow,
  sampleDashboard,
} from "./testData";
import { render } from "./testMarkup";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type CashflowView, type Dashboard } from "./types";

function inputValueAfterLabel(html: string, label: string): string | undefined {
  const start = html.indexOf(label);
  if (start < 0) {
    return undefined;
  }
  return html.slice(start).match(/<input[^>]*value="([^"]*)"/)?.[1];
}

describe("mortgage board", () => {
  it("renders the approved financing layout from household wealth and income", () => {
    const html = render(createElement(MortgageBoard, { dashboard: testDashboard(), cashflow: testCashflow() }));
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
    assert.equal(html.includes(de.mortgage.fundsTitle), true);
    assert.equal(html.includes(de.mortgage.leftAfter), true);
    assert.equal(html.includes(de.mortgage.pathNoSaving), true);
    assert.equal(html.includes(de.mortgage.sideCosts), true);
    assert.equal(html.includes(de.mortgage.liquidityReserve), true);
    assert.equal(html.includes(de.mortgage.withdrawalTax), true);
    assert.match(html, /CHF/);
    assert.doesNotMatch(html, /NaN/);
    assert.doesNotMatch(html, /Infinity/);
  });

  it("shows a zero liquidity reserve by default", () => {
    const html = render(createElement(MortgageBoard, { dashboard: testDashboard(), cashflow: testCashflow() }));
    assert.equal(inputValueAfterLabel(html, de.mortgage.liquidityReserve), "0");
  });

  it("shows a zero purchase price and a hint when income is missing", () => {
    const html = render(createElement(MortgageBoard, { dashboard: testDashboard(), cashflow: null }));
    assert.equal(html.includes(de.mortgage.missingIncome), true);
    assert.match(html, /CHF 0\.00/);
    assert.doesNotMatch(html, /NaN/);
  });
});

function testDashboard(): Dashboard {
  return sampleDashboard({
    headline: cashHeadline("200000"),
    accounts: [
      cashAccount(FREE_ASSETS_ACCOUNT, 1, "200000", "free_assets"),
      cashAccount(PILLAR_3A_ACCOUNT, 1, "40000", "pillar3a"),
    ],
  });
}

function testCashflow(): CashflowView {
  return sampleCashflow({
    people: [
      salariedPerson(1, "Person A", "8000", "10000", {
        salaryMonths: 13,
        annualGrossBase: "130000",
        annualNetBase: "104000",
        avgMonthlyNetBase: "8666.67",
        deductionRatePct: "20",
      }),
    ],
    householdIncl: { ...emptyTotals(), annualGrossIncome: "130000" },
  });
}

