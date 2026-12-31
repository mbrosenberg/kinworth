import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { wealthTotals } from "./pillars";
import { projectionInputsForScope } from "./projectionInputs";
import { legacyPension, salariedPerson, sampleAccount, sampleCashflow, sampleDashboard } from "./testData";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type CashflowView, type Dashboard } from "./types";

function dashboard(): Dashboard {
  return sampleDashboard({
    accounts: [
      sampleAccount(FREE_ASSETS_ACCOUNT, "broker", "free_assets", 1, "100000", "20000"),
      sampleAccount("Joint Cash", "cash", "free_assets", 3, null, "15000"),
      sampleAccount("Crypto Wallet", "crypto", "free_assets", 1, "8000", "0"),
      sampleAccount(PILLAR_3A_ACCOUNT, "broker", "pillar3a", 1, "30000", "0"),
      sampleAccount("Pension A", "cash", "pillar2", 1, null, "40000"),
    ],
    manuals: [legacyPension(2, "5000")],
  });
}

function cashflow(): CashflowView {
  return sampleCashflow({
    people: [person(1, "Person A", "120000", "7000"), person(2, "Person B", "80000", "5000")],
    householdBase: {
      monthlyNetIncome: "12000",
      monthlyExpenses: "4000",
      monthlySurplus: "8000",
      savingsRatePct: "66.6",
      annualGrossIncome: "200000",
      annualNetIncome: "144000",
      annualExpenses: "48000",
      annualSavings: "96000",
    },
    householdIncl: {
      monthlyNetIncome: "13000",
      monthlyExpenses: "4000",
      monthlySurplus: "9000",
      savingsRatePct: "69.2",
      annualGrossIncome: "200000",
      annualNetIncome: "156000",
      annualExpenses: "48000",
      annualSavings: "108000",
    },
  });
}

function person(memberId: number, name: string, annualGrossBase: string, monthlyNet: string) {
  return salariedPerson(memberId, name, monthlyNet, monthlyNet, { annualGrossBase, deductionRatePct: "0" });
}

describe("projection scope inputs", () => {
  it("splits household free assets into cash and invested buckets without double counting", () => {
    const book = dashboard();
    const inputs = projectionInputsForScope(book, cashflow(), null);
    const totals = wealthTotals(book);
    assert.equal(inputs.cash + inputs.investedFree, Number(totals.freeAssets));
    assert.equal(inputs.cash, 35000);
    assert.equal(inputs.investedFree, 108000);
    assert.equal(inputs.pillar3a, 30000);
    assert.equal(inputs.pillar2, 45000);
    assert.equal(inputs.pillar3aPersonCount, 2);
  });

  it("keeps the cash plus invested invariant in single-person mode", () => {
    const book = dashboard();
    const personA = projectionInputsForScope(book, cashflow(), 1);
    const scopedTotals = wealthTotals({
      ...book,
      accounts: book.accounts.filter((row) => row.ownerId === 1),
      manuals: [],
    });
    assert.equal(personA.cash + personA.investedFree, Number(scopedTotals.freeAssets));
    assert.equal(personA.cash, 20000);
    assert.equal(personA.investedFree, 108000);
    assert.equal(personA.pillar3aPersonCount, 1);

    const personB = projectionInputsForScope(book, cashflow(), 2);
    assert.equal(personB.cash + personB.investedFree, 0);
    assert.equal(personB.pillar2, 5000);
  });

  it("counts only people with earned income for pillar 3a", () => {
    const book = dashboard();
    book.familyMembers.push({ id: 4, name: "Child", kind: "person", sortOrder: 4 });
    const flow = cashflow();
    flow.people.push({ ...person(4, "Child", "0", "0"), hasIncome: false });
    assert.equal(projectionInputsForScope(book, flow, null).pillar3aPersonCount, 2);
    assert.equal(projectionInputsForScope(book, null, null).pillar3aPersonCount, 3);
  });
});
