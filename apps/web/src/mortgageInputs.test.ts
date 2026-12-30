import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { mortgageInputsForScope, mortgagePeople } from "./mortgageInputs";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type CashflowView, type Dashboard } from "./types";

function dashboard(): Dashboard {
  return {
    scope: null,
    headline: {
      cashBalanceChf: "0",
      investedCost: "0",
      cashPlusCost: "0",
      marketValue: "0",
      unrealizedPnl: "0",
      portfolioValue: "0",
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
      cashTotalBase: "0",
      pricesAsOf: null,
      fxAsOf: null,
      missingFx: false,
      manualAssetsTotal: "0",
      liabilitiesTotal: "0",
    },
    accounts: [
      account(FREE_ASSETS_ACCOUNT, "broker", "free_assets", 1, "100000", "20000"),
      account("Joint Cash", "cash", "free_assets", 3, null, "15000"),
      account(PILLAR_3A_ACCOUNT, "broker", "pillar3a", 1, "30000", "0"),
      account("Pension A", "cash", "pillar2", 1, null, "40000"),
    ],
    holdings: [],
    crypto: [],
    manuals: [
      {
        id: 1,
        name: "Legacy pension",
        category: "pillar2",
        isLiability: false,
        amount: "5000",
        currency: "CHF",
        ownerId: 2,
        notes: null,
        amountBase: "5000",
        signedBase: "5000",
        missingFx: false,
        updatedAt: "2026-01-01T00:00:00Z",
      },
    ],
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

function account(
  key: string,
  kind: "broker" | "cash",
  category: string,
  ownerId: number,
  marketValue: string | null,
  cashTotalBase: string,
) {
  return {
    key,
    kind,
    name: key,
    cashBalanceChf: cashTotalBase,
    cashUpdatedAt: null,
    investedCost: marketValue,
    marketValue,
    unrealizedPnl: "0",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 0,
    pricesComplete: true,
    cashLines: [],
    cashTotalBase,
    ownerId,
    category,
  };
}

function cashflow(): CashflowView {
  return {
    baseCurrency: "CHF",
    members: dashboard().familyMembers,
    incomes: [],
    expenses: [],
    people: [
      person(1, "Person A", "120000"),
      person(2, "Person B", "80000"),
    ],
    householdBase: emptyTotals(),
    householdIncl: { ...emptyTotals(), annualGrossIncome: "200000" },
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
    salaryMonths: 13,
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

describe("mortgage scope inputs", () => {
  it("lists person owners and skips the joint member", () => {
    assert.deepEqual(
      mortgagePeople(dashboard().familyMembers).map((member) => member.name),
      ["Person A", "Person B"],
    );
  });

  it("sums household wealth including joint accounts and every gross income", () => {
    const inputs = mortgageInputsForScope(dashboard(), cashflow(), null);
    assert.equal(inputs.freeWealth, 135000);
    assert.equal(inputs.pillar3a, 30000);
    assert.equal(inputs.pillar2, 45000);
    assert.equal(inputs.grossAnnualIncome, 200000);
  });

  it("keeps the 13th salary inside contractual annual gross income", () => {
    const view = cashflow();
    view.people[0] = {
      ...view.people[0],
      salaryMonths: 13,
      monthlyGross: "10000",
      monthlyGrossBase: "10000",
      annualGrossBase: "130000",
    };
    const inputs = mortgageInputsForScope(dashboard(), view, 1);
    assert.equal(inputs.grossAnnualIncome, 130000);
  });

  it("excludes joint wealth in single-person mode", () => {
    const personA = mortgageInputsForScope(dashboard(), cashflow(), 1);
    assert.equal(personA.freeWealth, 120000);
    assert.equal(personA.pillar3a, 30000);
    assert.equal(personA.pillar2, 40000);
    assert.equal(personA.grossAnnualIncome, 120000);

    const personB = mortgageInputsForScope(dashboard(), cashflow(), 2);
    assert.equal(personB.freeWealth, 0);
    assert.equal(personB.pillar2, 5000);
    assert.equal(personB.grossAnnualIncome, 80000);
  });
});
