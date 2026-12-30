import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { ProjectionBoard } from "./components/ProjectionBoard";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import { pillar3aMaximum } from "./lib/pillar3a";
import { DEFAULT_PROJECTION_ASSUMPTIONS } from "./lib/projection";
import { projectionAssumptionsKey } from "./projectionAssumptions";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type CashflowView, type Dashboard } from "./types";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

describe("projection board", () => {
  it("renders the planning layout with free numeric return inputs and no preset buttons", () => {
    const html = render(
      createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
    );
    assert.equal(html.includes(de.projection.title), true);
    assert.equal(html.includes(de.projection.subtitle), true);
    assert.equal(html.includes(de.projection.calculatorTitle.replace("&", "&amp;")), true);
    assert.equal(html.includes(de.projection.cashSaveTitle), true);
    assert.equal(html.includes(de.projection.investedTitle), true);
    assert.equal(html.includes(de.projection.chartTitle), true);
    assert.equal(html.includes(de.projection.annualDetailsYears.replace("{years}", "5")), true);
    assert.doesNotMatch(html, /Person A/);
    assert.doesNotMatch(html, /Person B/);
    assert.match(html, /CHF/);
    assert.doesNotMatch(html, /NaN/);
    assert.doesNotMatch(html, /Infinity/);
    assert.doesNotMatch(html, />4\s*%</);
    assert.doesNotMatch(html, />6\s*%</);
    assert.doesNotMatch(html, />8\s*%</);
    assert.doesNotMatch(html, />10\s*%</);
    assert.equal(html.includes(de.projection.percentPa), true);
    assert.equal(html.includes("2J"), true);
    assert.equal(html.includes("3J"), true);
    assert.equal(html.includes("5J"), true);
    assert.equal(html.includes("10J"), true);
    assert.equal(html.includes("15J"), true);
    assert.equal(html.includes("20J"), true);
    assert.equal(html.includes(de.projection.horizon), true);
    assert.match(html, /value="5"/);
    assert.match(html, /value="0.5"/);
    assert.match(html, /value="2"/);
    assert.equal(html.includes(de.projection.perYear), true);
    assert.equal(html.includes(escapeHtml(maximumLabel(1))), true);
    assert.equal(html.includes("2× Max"), false);
    assert.equal(
      html.includes(
        escapeHtml(
          de.projection.pillar3aHint.replace("{amount}", "0.00"),
        ),
      ),
      true,
    );
  });

  it("shows the annual Pillar 3a presets and monthly equivalent", () => {
    withStoredAssumptions({ pillar3aAnnual: 14_516 }, () => {
      const html = render(
        createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
      );
      assert.equal(html.includes(de.projection.perYear), true);
      assert.match(html, /id="projection-pillar3a-annual"/);
      assert.doesNotMatch(html, /id="projection-pillar3a-annual-levers"/);
      assert.match(html, /value="14516"/);
      assert.equal(html.includes(escapeHtml(maximumLabel(1))), true);
      assert.equal(html.includes("2× Max"), false);
      assert.equal(
        html.includes(
          escapeHtml(
            de.projection.pillar3aHint.replace("{amount}", "1'209.67"),
          ),
        ),
        true,
      );
    });
  });

  it("says that the amounts are nominal and leave out property", () => {
    const html = render(createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow: null }));
    assert.equal(html.includes(de.projection.basis), true);
    assert.equal(html.includes(escapeHtml(maximumLabel(2))), true);
  });

  it("keeps mortgage jump links and duplicate lever inputs off the planning board", () => {
    const html = render(
      createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
    );
    assert.equal((html.match(/value="5"/g) ?? []).length, 2);
  });

  it("renders a twenty-year horizon with spaced chart labels", () => {
    withStoredAssumptions({ horizonYears: 20 }, () => {
      const html = render(
        createElement(ProjectionBoard, { dashboard: sampleDashboard(), cashflow: sampleCashflow() }),
      );
      assert.equal(html.includes(de.projection.horizonQuick.replace("{years}", "20")), true);
      assert.equal(html.includes(translateYears(20)), true);
      assert.equal(html.includes(de.projection.today), true);
      assert.equal(html.includes("+20 J"), true);
      assert.equal(html.includes("+4 J"), true);
      assert.equal(html.includes("+10 J"), true);
      assert.doesNotMatch(html, /NaN/);
    });
  });
});

function maximumLabel(count: number): string {
  const amount = String(pillar3aMaximum(new Date().getFullYear()) * count).replace(/(?=(\d{3})+$)/g, "'");
  return de.projection.pillar3aMax.replace("{count}", String(count)).replace("{amount}", amount);
}

function translateYears(years: number): string {
  return de.projection.wealthInYears.replace("{years}", String(years));
}

function escapeHtml(value: string): string {
  return value.replaceAll("'", "&#x27;");
}

function withStoredAssumptions(
  patch: Partial<typeof DEFAULT_PROJECTION_ASSUMPTIONS>,
  run: () => void,
): void {
  const storage = ensureLocalStorage();
  const previous = storage.getItem(projectionAssumptionsKey(null));
  storage.setItem(
    projectionAssumptionsKey(null),
    JSON.stringify({ ...DEFAULT_PROJECTION_ASSUMPTIONS, ...patch }),
  );
  try {
    run();
  } finally {
    if (previous === null) {
      storage.removeItem(projectionAssumptionsKey(null));
    } else {
      storage.setItem(projectionAssumptionsKey(null), previous);
    }
  }
}

function ensureLocalStorage(): Storage {
  if (typeof localStorage !== "undefined") {
    return localStorage;
  }
  const data = new Map<string, string>();
  const storage = {
    getItem(key: string) {
      return data.get(key) ?? null;
    },
    setItem(key: string, value: string) {
      data.set(key, value);
    },
    removeItem(key: string) {
      data.delete(key);
    },
    clear() {
      data.clear();
    },
    key(index: number) {
      return [...data.keys()][index] ?? null;
    },
    get length() {
      return data.size;
    },
  } as Storage;
  Object.defineProperty(globalThis, "localStorage", { value: storage, configurable: true });
  return storage;
}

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
      cashAccount(PILLAR_3A_ACCOUNT, 1, "40000", "pillar3a"),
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

function cashAccount(key: string, ownerId: number, cash: string, category: string) {
  return {
    key,
    kind: "cash" as const,
    name: key,
    cashBalanceChf: cash,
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
    cashTotalBase: cash,
    ownerId,
    category,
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
    householdBase: {
      monthlyNetIncome: "8000",
      monthlyExpenses: "2500",
      monthlySurplus: "5500",
      savingsRatePct: "68.75",
      annualGrossIncome: "130000",
      annualNetIncome: "104000",
      annualExpenses: "30000",
      annualSavings: "74000",
    },
    householdIncl: {
      monthlyNetIncome: "8666.67",
      monthlyExpenses: "2500",
      monthlySurplus: "6166.67",
      savingsRatePct: "71.15",
      annualGrossIncome: "130000",
      annualNetIncome: "104000",
      annualExpenses: "30000",
      annualSavings: "74000",
    },
    categories: [],
    jointSplitBase: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    jointSplitIncl: { monthlyJointExpenses: "0", equal: [], proportional: [] },
    missingFx: false,
  };
}
