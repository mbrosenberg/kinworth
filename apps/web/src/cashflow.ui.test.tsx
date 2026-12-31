import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";

import { CashflowBoard } from "./components/CashflowBoard";
import { Header } from "./components/Header";
import { de } from "./i18n/de";
import { regularTotals, salariedPerson, sampleCashflow, sampleExpense, samplePeriod } from "./testData";
import { render } from "./testMarkup";
import type { CashflowView, FamilyMember, PersonCashflow } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

function person(memberId: number, name: string, monthlyNet: string, monthlyGross: string): PersonCashflow {
  return salariedPerson(memberId, name, monthlyNet, monthlyGross, {
    incomeSharePct: memberId === 1 ? "55.555556" : "44.444444",
    expensesMonthly: memberId === 1 ? "400" : "100",
    expenseRatePct: memberId === 1 ? "8" : "2.5",
    savingsMonthly: "0",
    savingsRatePct: "0",
    freeMonthly: memberId === 1 ? "4600" : "3900",
    freeRatePct: memberId === 1 ? "92" : "97.5",
  });
}

function testCashflow(): CashflowView {
  return sampleCashflow({
    expenses: [
      sampleExpense(1, "Rent", "housing", "2000", 3),
      sampleExpense(2, "Health cover", "health", "400", 1),
      sampleExpense(3, "Gym", "leisure", "100", 2),
      sampleExpense(4, "Shared levy", "other", "50", null),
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
    people: [person(1, "Person A", "5000", "6000"), person(2, "Person B", "4000", "4800")],
    householdBase: regularTotals(),
    householdIncl: regularTotals(),
    householdMonthly: samplePeriod("9000", "0", "2550", "800"),
    householdAnnual: samplePeriod("108000", "0", "30600", "9600"),
    expenseCategoryBreakdown: [
      { category: "housing", monthlyBase: "2000", sharePct: "78.4" },
      { category: "health", monthlyBase: "400", sharePct: "15.7" },
      { category: "leisure", monthlyBase: "100", sharePct: "3.9" },
      { category: "other", monthlyBase: "50", sharePct: "2.0" },
    ],
    savingCategoryBreakdown: [{ category: "etf_investments", monthlyBase: "800", sharePct: "100" }],
  });
}

function renderBoard(personFilter: number | null): string {
  return render(
    createElement(CashflowBoard, {
      cashflow: testCashflow(),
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
    const cashflow = testCashflow();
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
    const extras = { thirteenthSalaryBase: "5000", annualBonusBase: "1000", yearEndExtraBase: "6000" };
    cashflow.householdMonthly = { ...cashflow.householdMonthly, ...extras };
    cashflow.householdAnnual = { ...cashflow.householdAnnual, ...extras, income: "114000" };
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
