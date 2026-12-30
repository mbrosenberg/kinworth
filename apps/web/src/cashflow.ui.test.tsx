import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { CashflowBoard } from "./components/CashflowBoard";
import { Header } from "./components/Header";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import type { CashflowView, FamilyMember, PersonCashflow, RecurringExpenseView } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

function person(memberId: number, name: string, monthlyNet: string, monthlyGross: string): PersonCashflow {
  return {
    memberId,
    name,
    kind: "person",
    currency: "CHF",
    monthlyGross,
    monthlyNet,
    monthlyAllowance: "0",
    salaryMonths: 12,
    annualBonusGross: "0",
    annualBonusNet: "0",
    monthlyGrossBase: monthlyGross,
    monthlyNetBase: monthlyNet,
    monthlyAllowanceBase: "0",
    annualBonusGrossBase: "0",
    annualBonusNetBase: "0",
    annualGrossBase: String(Number(monthlyGross) * 12),
    annualNetBase: String(Number(monthlyNet) * 12),
    avgMonthlyNetBase: monthlyNet,
    deductionRatePct: "16.666666",
    salaryNetMonthly: monthlyNet,
    allowanceMonthly: "0",
    totalIncomeMonthly: monthlyNet,
    incomeSharePct: memberId === 1 ? "55.555556" : "44.444444",
    expensesMonthly: memberId === 1 ? "400" : "100",
    expenseRatePct: memberId === 1 ? "8" : "2.5",
    savingsMonthly: "0",
    savingsRatePct: "0",
    freeMonthly: memberId === 1 ? "4600" : "3900",
    freeRatePct: memberId === 1 ? "92" : "97.5",
    missingFx: false,
    hasIncome: true,
  };
}

function expense(
  id: number,
  name: string,
  category: string,
  monthlyBase: string,
  ownerId: number | null,
): RecurringExpenseView {
  return {
    id,
    name,
    category,
    amount: monthlyBase,
    currency: "CHF",
    frequency: "monthly",
    ownerId,
    notes: null,
    monthlyNative: monthlyBase,
    annualNative: String(Number(monthlyBase) * 12),
    amountBase: monthlyBase,
    monthlyBase,
    annualBase: String(Number(monthlyBase) * 12),
    missingFx: false,
  };
}

function sampleCashflow(): CashflowView {
  const people = [person(1, "Person A", "5000", "6000"), person(2, "Person B", "4000", "4800")];
  return {
    baseCurrency: "CHF",
    members,
    incomes: [],
    expenses: [
      expense(1, "Rent", "housing", "2000", 3),
      expense(2, "Health cover", "health", "400", 1),
      expense(3, "Gym", "leisure", "100", 2),
      expense(4, "Shared levy", "other", "50", null),
    ],
    savings: [
      {
        id: 1,
        name: "ETF plan",
        category: "etf_investments",
        amount: "800",
        currency: "CHF",
        frequency: "monthly",
        ownerId: 1,
        notes: null,
        monthlyNative: "800",
        annualNative: "9600",
        amountBase: "800",
        monthlyBase: "800",
        annualBase: "9600",
        missingFx: false,
        splits: [],
      },
    ],
    people,
    householdBase: {
      monthlyNetIncome: "9000",
      monthlyExpenses: "2550",
      monthlySurplus: "6450",
      savingsRatePct: "71.666666",
      annualGrossIncome: "129600",
      annualNetIncome: "108000",
      annualExpenses: "30600",
      annualSavings: "77400",
    },
    householdIncl: {
      monthlyNetIncome: "9000",
      monthlyExpenses: "2550",
      monthlySurplus: "6450",
      savingsRatePct: "71.666666",
      annualGrossIncome: "129600",
      annualNetIncome: "108000",
      annualExpenses: "30600",
      annualSavings: "77400",
    },
    categories: [
      { category: "housing", monthlyBase: "2000", sharePct: "78.4" },
      { category: "health", monthlyBase: "400", sharePct: "15.7" },
    ],
    expenseCategoryBreakdown: [
      { category: "housing", monthlyBase: "2000", sharePct: "78.4" },
      { category: "health", monthlyBase: "400", sharePct: "15.7" },
      { category: "leisure", monthlyBase: "100", sharePct: "3.9" },
      { category: "other", monthlyBase: "50", sharePct: "2.0" },
    ],
    savingCategoryBreakdown: [{ category: "etf_investments", monthlyBase: "800", sharePct: "100" }],
    jointSplitBase: {
      monthlyJointExpenses: "2050",
      equal: [
        { memberId: 1, name: "Person A", amount: "1025", sharePct: "50" },
        { memberId: 2, name: "Person B", amount: "1025", sharePct: "50" },
      ],
      proportional: [
        { memberId: 1, name: "Person A", amount: "1138.89", sharePct: "55.6" },
        { memberId: 2, name: "Person B", amount: "911.11", sharePct: "44.4" },
      ],
    },
    jointSplitIncl: {
      monthlyJointExpenses: "2050",
      equal: [
        { memberId: 1, name: "Person A", amount: "1025", sharePct: "50" },
        { memberId: 2, name: "Person B", amount: "1025", sharePct: "50" },
      ],
      proportional: [
        { memberId: 1, name: "Person A", amount: "1138.89", sharePct: "55.6" },
        { memberId: 2, name: "Person B", amount: "911.11", sharePct: "44.4" },
      ],
    },
    incomeMonthly: "9000",
    allowanceMonthly: "0",
    expensesMonthly: "2550",
    savingsMonthly: "800",
    freeMonthly: "5650",
    expenseSharePct: "28.333333",
    savingsSharePct: "8.888889",
    freeSharePct: "62.777778",
    missingFx: false,
  };
}

function renderBoard(personFilter: number | null): string {
  return render(
    createElement(CashflowBoard, {
      cashflow: sampleCashflow(),
      personFilter,
      onEditExpense: () => undefined,
      onDeleteExpense: () => undefined,
      onAddExpense: () => undefined,
      onAddIncome: () => undefined,
      onAddSaving: () => undefined,
      onAddTax: () => undefined,
      onManageCategories: () => undefined,
    }),
  );
}

describe("cash-flow person filter UI", () => {
  it("shows the global person filter on the Cashflow tab", () => {
    const html = render(
      createElement(Header, {
        view: "cashflow",
        members,
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.personFilter.all));
    assert.match(html, /Person A/);
    assert.match(html, /Person B/);
    assert.doesNotMatch(html, new RegExp(`>${de.manage.joint}<`));
    assert.match(html, /aria-label="Personenansicht"/);
  });

  it("shows the redesigned household cash-flow board", () => {
    const html = renderBoard(null);
    assert.match(html, new RegExp(de.cashflow.pageTitle));
    assert.match(html, new RegExp(de.cashflow.periodMonth));
    assert.match(html, new RegExp(de.cashflow.periodYear));
    assert.match(html, new RegExp(de.cashflow.addIncome.replace("+", "\\+")));
    assert.match(html, new RegExp(de.cashflow.addExpense.replace("+", "\\+")));
    assert.match(html, new RegExp(de.cashflow.addSaving.replace("+", "\\+")));
    assert.match(html, new RegExp(de.cashflow.addTax.replace("+", "\\+")));
    assert.match(html, new RegExp(de.cashflow.incomeCard));
    assert.match(html, new RegExp(de.cashflow.taxCard));
    assert.match(html, new RegExp(de.cashflow.expenseCard));
    assert.match(html, /Sparen &amp; Rücklagen/);
    assert.match(html, new RegExp(de.cashflow.freeCard));
    assert.match(html, new RegExp(de.cashflow.distributionTitle));
    assert.match(html, new RegExp(de.cashflow.categoriesTitle));
    assert.match(html, /Sparen &amp; Rücklagen nach Kategorie/);
    assert.match(html, new RegExp(de.cashflow.byPersonTitle));
    assert.match(html, /Person A/);
    assert.match(html, /Person B/);
    assert.match(html, /Rent/);
    assert.match(html, /Health cover/);
    assert.match(html, /Gym/);
    assert.match(html, /Shared levy/);
    assert.match(html, /9&#x27;000/);
    assert.doesNotMatch(html, /50 %/);
    assert.doesNotMatch(html, /Inkl\. 50/);
    assert.doesNotMatch(html, />Basis</);
    assert.doesNotMatch(html, /Inkl\. 13/);
  });

  it("keeps monthly income on regular take-home and hides year-end extras", () => {
    const cashflow = sampleCashflow();
    cashflow.people[0] = {
      ...cashflow.people[0],
      salaryMonths: 13,
      annualBonusNet: "1000",
      annualBonusNetBase: "1000",
      thirteenthSalaryBase: "5000",
      yearEndExtraBase: "6000",
      regularMonthlyIncome: "5000",
      totalIncomeMonthly: "5000",
      incomeAnnual: "66000",
    };
    cashflow.thirteenthSalaryBase = "5000";
    cashflow.annualBonusBase = "1000";
    cashflow.yearEndExtraBase = "6000";
    cashflow.incomeMonthly = "9000";
    cashflow.incomeAnnual = "114000";
    const html = render(
      createElement(CashflowBoard, {
        cashflow,
        personFilter: null,
        onEditExpense: () => undefined,
        onDeleteExpense: () => undefined,
      }),
    );
    assert.match(html, /9&#x27;000/);
    assert.doesNotMatch(html, /am Jahresende/);
    assert.doesNotMatch(html, /13\. Lohn/);
    assert.doesNotMatch(html, /Bonus/);
    assert.doesNotMatch(html, /9&#x27;500/);
  });

  it("shows one person's income and expenses and hides the household split", () => {
    const html = renderBoard(1);
    assert.match(html, /Person A/);
    assert.doesNotMatch(html, /Person B/);
    assert.match(html, /Health cover/);
    assert.doesNotMatch(html, /Rent/);
    assert.doesNotMatch(html, /Gym/);
    assert.doesNotMatch(html, /Shared levy/);
    assert.match(html, /5&#x27;000/);
    assert.doesNotMatch(html, new RegExp(de.cashflow.byPersonTitle));
  });

  it("falls back to the household view when a stale Joint id is passed to the board", () => {
    const html = renderBoard(3);
    assert.match(html, /Rent/);
    assert.match(html, /Health cover/);
    assert.match(html, new RegExp(de.cashflow.byPersonTitle));
  });
});

describe("people totals", () => {
});
