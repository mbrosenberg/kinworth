import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { sampleAccount, sampleCashflow, sampleDashboard, savingEntry } from "./testData";
import { monthlySavingForScope } from "./savingPlan";

describe("monthly saving", () => {
  const cashflow = sampleCashflow({
    savings: [
      savingEntry(1, "etf_investments", "1000", 1),
      savingEntry(2, "pillar_3a", "600", 2),
      savingEntry(3, "pillar_2", "300", 1),
      savingEntry(4, "cash_reserves", "500", 1, { 1: "200", 2: "300" }),
    ],
  });

  it("sorts planned savings into free assets and the pillars", () => {
    assert.deepEqual(monthlySavingForScope(sampleDashboard(), cashflow, null), {
      freeWealth: 1500,
      pillar3a: 600,
      pillar2: 300,
      incomplete: false,
    });
  });

  it("counts only the own share of one person", () => {
    const saving = monthlySavingForScope(sampleDashboard(), cashflow, 2);
    assert.deepEqual(saving, { freeWealth: 300, pillar3a: 600, pillar2: 0, incomplete: false });
  });

  it("says when a saving has no exchange rate, and does not count it", () => {
    const entry = { ...savingEntry(1, "etf_investments", "1000", 1), monthlyBase: null, missingFx: true };
    const saving = monthlySavingForScope(sampleDashboard(), sampleCashflow({ savings: [entry] }), null);
    assert.deepEqual(saving, { freeWealth: 0, pillar3a: 0, pillar2: 0, incomplete: true });
    assert.equal(monthlySavingForScope(sampleDashboard(), sampleCashflow({ savings: [entry] }), 2).incomplete, false);
  });

  it("takes the growth of the pension fund from the two latest certificates", () => {
    const account = {
      ...sampleAccount("Pension A", "cash", "pillar2", 1, null, "130000"),
      pillar2Entries: [
        { year: 2022, valueChf: "10000", updatedAt: "" },
        { year: 2026, valueChf: "130000", updatedAt: "" },
        { year: 2024, valueChf: "106000", updatedAt: "" },
      ],
    };
    const dashboard = sampleDashboard({ accounts: [account] });
    assert.equal(monthlySavingForScope(dashboard, cashflow, null).pillar2, 1000);
    assert.equal(monthlySavingForScope(dashboard, cashflow, 2).pillar2, 0);
  });
});
