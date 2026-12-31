import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { mortgageInputsForScope, mortgagePeople } from "./mortgageInputs";
import {
  emptyTotals,
  legacyPension,
  sampleAccount,
  sampleCashflow,
  sampleDashboard,
  samplePerson,
} from "./testData";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type CashflowView, type Dashboard } from "./types";

function dashboard(): Dashboard {
  return sampleDashboard({
    accounts: [
      sampleAccount(FREE_ASSETS_ACCOUNT, "broker", "free_assets", 1, "100000", "20000"),
      sampleAccount("Joint Cash", "cash", "free_assets", 3, null, "15000"),
      sampleAccount(PILLAR_3A_ACCOUNT, "broker", "pillar3a", 1, "30000", "0"),
      sampleAccount("Pension A", "cash", "pillar2", 1, null, "40000"),
    ],
    manuals: [legacyPension(2, "5000")],
  });
}

function cashflow(): CashflowView {
  return sampleCashflow({
    people: [
      samplePerson(1, "Person A", { annualGrossBase: "120000", salaryMonths: 13 }),
      samplePerson(2, "Person B", { annualGrossBase: "80000", salaryMonths: 13 }),
    ],
    householdIncl: { ...emptyTotals(), annualGrossIncome: "200000" },
  });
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
