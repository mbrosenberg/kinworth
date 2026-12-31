import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { filterCashflowForPerson, isSharedExpense } from "./cashflowFilter";
import { regularTotals, salariedPerson, sampleCashflow, sampleExpense } from "./testData";
import type { CashflowView, FamilyMember } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

function testCashflow(): CashflowView {
  const people = [salariedPerson(1, "Person A", "5000", "6000"), salariedPerson(2, "Person B", "4000", "4800")];
  const expenses = [
    sampleExpense(1, "Rent", "housing", "2000", 3),
    sampleExpense(2, "Health cover", "health", "400", 1),
    sampleExpense(3, "Gym", "leisure", "100", 2),
    sampleExpense(4, "Shared levy", "other", "50", null),
  ];
  return sampleCashflow({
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
    householdBase: regularTotals(),
    householdIncl: regularTotals(),
  });
}

describe("cash-flow person filter", () => {
  it("treats a null owner and the Joint member as shared expenses", () => {
    assert.equal(isSharedExpense(null, members), true);
    assert.equal(isSharedExpense(3, members), true);
    assert.equal(isSharedExpense(1, members), false);
  });

  it("keeps the household view unchanged for Haushalt", () => {
    const cashflow = testCashflow();
    const filtered = filterCashflowForPerson(cashflow, null);
    assert.equal(filtered, cashflow);
    assert.deepEqual(
      filtered.expenses.map((row) => row.name),
      ["Rent", "Health cover", "Gym", "Shared levy"],
    );
    assert.equal(filtered.householdBase.monthlyNetIncome, "9000");
    assert.equal(filtered.householdBase.monthlyExpenses, "2550");
  });

  it("keeps one person's income and personal expenses, and drops shared costs", () => {
    const filtered = filterCashflowForPerson(testCashflow(), 1);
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
      filtered.expenseCategoryBreakdown.map((row) => row.category),
      ["health"],
    );
  });

  it("falls back to the household view when the Joint member id is selected", () => {
    const cashflow = testCashflow();
    const filtered = filterCashflowForPerson(cashflow, 3);
    assert.equal(filtered, cashflow);
    assert.equal(filtered.householdBase.monthlyExpenses, "2550");
  });

  it("keeps the 13th salary and bonus out of monthly income and adds them in the annual view", () => {
    const cashflow = testCashflow();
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
    };
    const filtered = filterCashflowForPerson(cashflow, 1);
    assert.equal(filtered.householdMonthly.income, "5000");
    assert.equal(filtered.householdBase.monthlyNetIncome, "5000");
    assert.equal(filtered.householdBase.annualGrossIncome, "72000");
    assert.equal(filtered.householdBase.annualNetIncome, "60000");
    assert.equal(filtered.householdBase.annualExpenses, "4800");
    assert.equal(filtered.householdBase.annualSavings, "55200");
    assert.equal(filtered.householdIncl.annualGrossIncome, "79200");
    assert.equal(filtered.householdIncl.annualNetIncome, "66000");
    assert.equal(filtered.householdIncl.annualSavings, "61200");
    assert.equal(filtered.householdMonthly.yearEndExtraBase, "6000");
    assert.equal(filtered.householdAnnual.income, "66000");
    assert.equal(filtered.people[0]?.totalIncomeMonthly, "5000");
    assert.equal(filtered.people[0]?.incomeAnnual, "66000");
  });

  it("adds up what has an exchange rate, like the household view", () => {
    const cashflow = testCashflow();
    cashflow.expenses.push({ ...sampleExpense(5, "Trip", "leisure", "0", 1), currency: "USD", monthlyBase: null, missingFx: true });
    const filtered = filterCashflowForPerson(cashflow, 1);
    assert.equal(filtered.householdMonthly.expenses, "400");
    assert.equal(filtered.missingFx, true);

    cashflow.expenses.push({ ...sampleExpense(6, "Course", "health", "0", 1), currency: "USD", monthlyBase: null, missingFx: true });
    const health = filterCashflowForPerson(cashflow, 1).expenseCategoryBreakdown.find((row) => row.category === "health");
    assert.equal(health?.monthlyBase, "400", "one unknown amount does not hide the category");
    cashflow.expenses.pop();

    cashflow.expenses = cashflow.expenses.filter((row) => row.id !== 2);
    assert.equal(filterCashflowForPerson(cashflow, 1).householdMonthly.expenses, null, "nothing known is not zero");
  });

  it("keeps the salary when the allowance has no exchange rate", () => {
    const cashflow = testCashflow();
    cashflow.people[0] = { ...cashflow.people[0], allowanceMonthly: null, regularMonthlyIncome: null, totalIncomeMonthly: null };
    const filtered = filterCashflowForPerson(cashflow, 1);
    assert.equal(filtered.householdMonthly.income, "5000");
    assert.equal(filtered.peopleMonthly[0]?.income, "5000");
    assert.equal(filtered.householdAnnual.income, "60000");
  });
});
