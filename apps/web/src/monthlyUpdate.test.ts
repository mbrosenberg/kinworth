import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { monthlyRows, planMonthlyUpdate } from "./monthlyUpdate";
import type { AccountSnapshot, CashLine } from "./types";

function line(currency: string, amount: string): CashLine {
  return { currency, amount, amountBase: amount, updatedAt: "2024-06-01T00:00:00Z", missingFx: false };
}

function account(key: string, patch: Partial<AccountSnapshot>): AccountSnapshot {
  return {
    key,
    kind: "cash",
    name: key,
    cashBalanceChf: "0",
    cashUpdatedAt: null,
    investedCost: null,
    marketValue: null,
    unrealizedPnl: null,
    realizedPnl: null,
    dividends: null,
    interest: null,
    transactionCount: 0,
    pricesComplete: true,
    cashLines: [],
    cashTotalBase: null,
    ownerId: null,
    ...patch,
  };
}

const pension = account("Pension", {
  category: "pillar2",
  latestPillar2Year: 2023,
  pillar2Entries: [{ year: 2023, valueChf: "50000", updatedAt: "2023-12-31T00:00:00Z" }],
});

describe("monthly update", () => {
  it("offers one field per stored currency and skips brokers", () => {
    const rows = monthlyRows([
      account("Travel", { cashLines: [line("EUR", "100"), line("USD", "20")] }),
      account("Empty", {}),
      account("Depot", { kind: "broker", cashLines: [line("CHF", "5")] }),
    ]);
    assert.deepEqual(
      rows.map((row) => [row.id, row.stored]),
      [
        ["Travel:EUR", "100"],
        ["Travel:USD", "20"],
        ["Empty:CHF", "0"],
      ],
    );
  });

  it("leaves out a pension depot, which its positions value", () => {
    assert.deepEqual(monthlyRows([{ ...pension, kind: "broker" }]), []);
  });

  it("saves a changed balance in its own currency and leaves the others alone", () => {
    const rows = monthlyRows([account("Travel", { cashLines: [line("EUR", "100"), line("USD", "20")] })]);
    assert.deepEqual(planMonthlyUpdate(rows, { "Travel:EUR": " 150 ", "Travel:USD": "" }, 2024), [
      { kind: "cash", accountKey: "Travel", currency: "EUR", amount: "150" },
    ]);
  });

  it("carries a pension value into a new year once", () => {
    const rows = monthlyRows([pension]);
    assert.deepEqual(planMonthlyUpdate(rows, {}, 2024), [
      { kind: "pillar2", accountKey: "Pension", year: 2024, valueChf: "50000" },
    ]);
    assert.deepEqual(planMonthlyUpdate(rows, {}, 2023), []);
  });
});
