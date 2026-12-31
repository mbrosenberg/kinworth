import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { computePreviewCashflow } from "./cashflowPreview";
import type { FamilyMember } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

describe("preview cash-flow income", () => {
  it("keeps the 13th salary and bonus out of monthly income and adds them on top of the year", () => {
    const view = computePreviewCashflow(
      members,
      [
        {
          memberId: 1,
          monthlyGross: "8000",
          monthlyNet: "6000",
          monthlyAllowance: "200",
          salaryMonths: 13,
          annualBonusGross: "2000",
          annualBonusNet: "1500",
          currency: "CHF",
          updatedAt: "2024-06-01T00:00:00Z",
        },
        {
          memberId: 2,
          monthlyGross: "4000",
          monthlyNet: "3000",
          monthlyAllowance: "100",
          salaryMonths: 13,
          annualBonusGross: "0",
          annualBonusNet: "0",
          currency: "CHF",
          updatedAt: "2024-06-01T00:00:00Z",
        },
      ],
      [
        {
          id: 1,
          name: "Rent",
          category: "housing",
          amount: "2000",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          updatedAt: "2024-06-01T00:00:00Z",
        },
      ],
      "CHF",
      [
        {
          id: 1,
          name: "Reserve",
          category: "cash_reserves",
          amount: "400",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          updatedAt: "2024-06-01T00:00:00Z",
          splits: [],
        },
      ],
    );

    assert.equal(view.people[0]?.regularMonthlyIncome, "6200");
    assert.equal(view.people[0]?.totalIncomeMonthly, "6200");
    assert.equal(view.people[0]?.thirteenthSalaryBase, "6000");
    assert.equal(view.people[0]?.yearEndExtraBase, "7500");
    assert.equal(view.householdMonthly.income, "9300");
    assert.equal(view.householdMonthly.free, "6900");
    assert.equal(view.householdMonthly.yearEndExtraBase, "10500");
    assert.equal(view.householdAnnual.income, "122100");
    assert.equal(view.people[0]?.incomeAnnual, "81900");
    assert.equal(view.people[0]?.annualGrossBase, "108400");
    assert.equal(view.householdIncl.annualGrossIncome, "161600");
  });

  it("subtracts taxes from free cash and reports after-tax shares", () => {
    const view = computePreviewCashflow(
      members,
      [
        {
          memberId: 1,
          monthlyGross: "8000",
          monthlyNet: "6000",
          monthlyAllowance: "0",
          salaryMonths: 12,
          annualBonusGross: "0",
          annualBonusNet: "0",
          currency: "CHF",
          updatedAt: "2024-06-01T00:00:00Z",
        },
      ],
      [
        {
          id: 1,
          name: "Rent",
          category: "housing",
          amount: "2000",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          updatedAt: "2024-06-01T00:00:00Z",
        },
      ],
      "CHF",
      [
        {
          id: 1,
          name: "Reserve",
          category: "cash_reserves",
          amount: "500",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          updatedAt: "2024-06-01T00:00:00Z",
          splits: [],
        },
      ],
      undefined,
      undefined,
      [
        {
          id: 1,
          name: "Income tax",
          category: "taxes",
          amount: "1000",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          updatedAt: "2024-06-01T00:00:00Z",
          splits: [],
        },
      ],
    );

    assert.equal(view.householdMonthly.taxes, "1000");
    assert.equal(view.householdMonthly.incomeAfterTax, "5000");
    assert.equal(view.householdMonthly.free, "2500");
    assert.equal(view.householdMonthly.taxesSharePct, "16.666666");
    assert.equal(view.householdMonthly.expenseAfterTaxPct, "40");
    assert.equal(view.householdMonthly.savingsAfterTaxPct, "10");
    assert.equal(view.people[0]?.taxesMonthly, "1000");
    assert.equal(view.householdAnnual.taxes, "12000");
    assert.equal(view.householdAnnual.incomeAfterTax, "60000");
  });
});
