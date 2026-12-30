import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { filterCashflowForPerson, isSharedExpense } from "./cashflowFilter";
import type {
  CashflowView,
  FamilyMember,
  HouseholdTotals,
  PersonCashflow,
  RecurringExpenseView,
} from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

function person(
  memberId: number,
  name: string,
  monthlyNet: string,
  monthlyGross: string,
): PersonCashflow {
  return {
    memberId,
    name,
    kind: "person",
    currency: "CHF",
    monthlyGross,
    monthlyNet,
    salaryMonths: 12,
    annualBonusGross: "0",
    annualBonusNet: "0",
    monthlyGrossBase: monthlyGross,
    monthlyNetBase: monthlyNet,
    annualBonusGrossBase: "0",
    annualBonusNetBase: "0",
    annualGrossBase: String(Number(monthlyGross) * 12),
    annualNetBase: String(Number(monthlyNet) * 12),
    avgMonthlyNetBase: monthlyNet,
    deductionRatePct: "16.666666",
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

function household(income: string, expenses: string): HouseholdTotals {
  const surplus = String(Number(income) - Number(expenses));
  return {
    monthlyNetIncome: income,
    monthlyExpenses: expenses,
    monthlySurplus: surplus,
    savingsRatePct: String((Number(surplus) / Number(income)) * 100),
    annualGrossIncome: String(Number(income) * 12),
    annualNetIncome: String(Number(income) * 12),
    annualExpenses: String(Number(expenses) * 12),
    annualSavings: String(Number(surplus) * 12),
  };
}

function sampleCashflow(): CashflowView {
  const people = [person(1, "Person A", "5000", "6000"), person(2, "Person B", "4000", "4800")];
  const expenses = [
    expense(1, "Rent", "housing", "2000", 3),
    expense(2, "Health cover", "health", "400", 1),
    expense(3, "Gym", "leisure", "100", 2),
    expense(4, "Shared levy", "other", "50", null),
  ];
  const totals = household("9000", "2550");
  return {
    baseCurrency: "CHF",
    members,
    incomes: people.map((row) => ({
      memberId: row.memberId,
      monthlyGross: row.monthlyGross,
      monthlyNet: row.monthlyNet,
      monthlyAllowance: "0",
      salaryMonths: row.salaryMonths,
      annualBonusGross: row.annualBonusGross,
      annualBonusNet: row.annualBonusNet,
      currency: row.currency,
      updatedAt: "2024-06-01T00:00:00Z",
    })),
    expenses,
    people,
    householdBase: totals,
    householdIncl: totals,
    categories: [
      { category: "housing", monthlyBase: "2000", sharePct: "78.431372" },
      { category: "health", monthlyBase: "400", sharePct: "15.686274" },
      { category: "leisure", monthlyBase: "100", sharePct: "3.921568" },
      { category: "other", monthlyBase: "50", sharePct: "1.960784" },
    ],
    jointSplitBase: {
      monthlyJointExpenses: "2050",
      equal: [
        { memberId: 1, name: "Person A", amount: "1025", sharePct: "50" },
        { memberId: 2, name: "Person B", amount: "1025", sharePct: "50" },
      ],
      proportional: [
        { memberId: 1, name: "Person A", amount: "1138.888888", sharePct: "55.555555" },
        { memberId: 2, name: "Person B", amount: "911.111111", sharePct: "44.444444" },
      ],
    },
    jointSplitIncl: {
      monthlyJointExpenses: "2050",
      equal: [
        { memberId: 1, name: "Person A", amount: "1025", sharePct: "50" },
        { memberId: 2, name: "Person B", amount: "1025", sharePct: "50" },
      ],
      proportional: [
        { memberId: 1, name: "Person A", amount: "1138.888888", sharePct: "55.555555" },
        { memberId: 2, name: "Person B", amount: "911.111111", sharePct: "44.444444" },
      ],
    },
    missingFx: false,
  };
}

describe("cash-flow person filter", () => {
  it("treats a null owner and the Joint member as shared expenses", () => {
    assert.equal(isSharedExpense(null, members), true);
    assert.equal(isSharedExpense(3, members), true);
    assert.equal(isSharedExpense(1, members), false);
  });

  it("keeps the household view unchanged for Haushalt", () => {
    const cashflow = sampleCashflow();
    const filtered = filterCashflowForPerson(cashflow, null);
    assert.equal(filtered, cashflow);
    assert.deepEqual(
      filtered.expenses.map((row) => row.name),
      ["Rent", "Health cover", "Gym", "Shared levy"],
    );
    assert.equal(filtered.householdBase.monthlyNetIncome, "9000");
    assert.equal(filtered.householdBase.monthlyExpenses, "2550");
    assert.equal(filtered.jointSplitBase.monthlyJointExpenses, "2050");
  });

  it("keeps one person's income and personal expenses, and drops shared costs", () => {
    const filtered = filterCashflowForPerson(sampleCashflow(), 1);
    assert.deepEqual(
      filtered.people.map((row) => row.name),
      ["Person A"],
    );
    assert.deepEqual(
      filtered.expenses.map((row) => row.name),
      ["Health cover"],
    );
    assert.equal(filtered.householdBase.monthlyNetIncome, "5000");
    assert.equal(filtered.householdBase.monthlyExpenses, "400");
    assert.equal(filtered.householdBase.monthlySurplus, "4600");
    assert.equal(filtered.householdBase.savingsRatePct, "92");
    assert.equal(filtered.householdBase.annualNetIncome, "60000");
    assert.equal(filtered.householdBase.annualExpenses, "4800");
    assert.deepEqual(
      filtered.categories.map((row) => row.category),
      ["health"],
    );
  });

  it("falls back to the household view when the Joint member id is selected", () => {
    const cashflow = sampleCashflow();
    const filtered = filterCashflowForPerson(cashflow, 3);
    assert.equal(filtered, cashflow);
    assert.equal(filtered.householdBase.monthlyExpenses, "2550");
  });

  it("keeps the 13th salary and bonus out of monthly income and adds them in the annual view", () => {
    const cashflow = sampleCashflow();
    cashflow.people[0] = {
      ...cashflow.people[0],
      salaryMonths: 13,
      annualBonusGross: "1200",
      annualBonusNet: "1000",
      annualBonusGrossBase: "1200",
      annualBonusNetBase: "1000",
      annualGrossBase: "79200",
      annualNetBase: "66000",
      avgMonthlyNetBase: "5500",
      thirteenthSalaryBase: "5000",
      yearEndExtraBase: "6000",
      regularMonthlyIncome: "5000",
      totalIncomeMonthly: "5000",
    };
    const filtered = filterCashflowForPerson(cashflow, 1);
    assert.equal(filtered.incomeMonthly, "5000");
    assert.equal(filtered.householdMonthly?.income, "5000");
    assert.equal(filtered.householdBase.monthlyNetIncome, "5000");
    assert.equal(filtered.householdBase.annualGrossIncome, "72000");
    assert.equal(filtered.householdBase.annualNetIncome, "60000");
    assert.equal(filtered.householdBase.annualExpenses, "4800");
    assert.equal(filtered.householdBase.annualSavings, "55200");
    assert.equal(filtered.householdIncl.annualGrossIncome, "79200");
    assert.equal(filtered.householdIncl.annualNetIncome, "66000");
    assert.equal(filtered.householdIncl.annualSavings, "61200");
    assert.equal(filtered.yearEndExtraBase, "6000");
    assert.equal(filtered.incomeAnnual, "66000");
    assert.equal(filtered.householdAnnual?.income, "66000");
    assert.equal(filtered.people[0]?.totalIncomeMonthly, "5000");
    assert.equal(filtered.people[0]?.incomeAnnual, "66000");
  });

  it("adds up what has an exchange rate, like the household view", () => {
    const cashflow = sampleCashflow();
    cashflow.expenses.push({ ...expense(5, "Trip", "leisure", "0", 1), currency: "USD", monthlyBase: null, missingFx: true });
    const filtered = filterCashflowForPerson(cashflow, 1);
    assert.equal(filtered.expensesMonthly, "400");
    assert.equal(filtered.missingFx, true);

    cashflow.expenses.push({ ...expense(6, "Course", "health", "0", 1), currency: "USD", monthlyBase: null, missingFx: true });
    const health = filterCashflowForPerson(cashflow, 1).categories.find((row) => row.category === "health");
    assert.equal(health?.monthlyBase, "400", "one unknown amount does not hide the category");
    cashflow.expenses.pop();

    cashflow.expenses = cashflow.expenses.filter((row) => row.id !== 2);
    assert.equal(filterCashflowForPerson(cashflow, 1).expensesMonthly, null, "nothing known is not zero");
  });
});
