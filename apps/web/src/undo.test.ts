import assert from "node:assert/strict";
import { describe, it } from "node:test";

import type { LedgerClient } from "./api";
import {
  allocationToInput,
  cryptoToInput,
  expenseToInput,
  incomeUndoRows,
  isZeroAmount,
  manualToInput,
  previousCashAmount,
  restoreUndo,
  type UndoAction,
} from "./undo";
import { FREE_ASSETS_ACCOUNT, type AccountSnapshot, type CryptoRow, type ManualRow } from "./types";

function sampleAccount(): AccountSnapshot {
  return {
    key: FREE_ASSETS_ACCOUNT,
    kind: "broker",
    name: "Sample Brokerage",
    cashBalanceChf: "40",
    cashUpdatedAt: "2024-06-01T00:00:00Z",
    investedCost: "0",
    marketValue: "0",
    unrealizedPnl: "0",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 0,
    pricesComplete: true,
    cashLines: [{ currency: "CHF", amount: "40", amountBase: "40", updatedAt: "2024-06-01T00:00:00Z", missingFx: false }],
    cashTotalBase: "40",
    ownerId: 1,
  };
}

function sampleCrypto(): CryptoRow {
  return {
    id: 7,
    symbol: "BTC",
    name: "Sample Coin",
    walletLabel: "Sample Wallet",
    accountKey: "Wallet",
    quantity: "0.25",
    avgBuyPrice: "100",
    costCurrency: "CHF",
    costBasis: "25",
    price: "120",
    priceCurrency: "CHF",
    priceAsOf: "2024-06-01",
    priceSource: "manual",
    marketValue: "30",
    unrealizedPnl: "5",
    missingPrice: false,
    missingFx: false,
    ownerId: 1,
    institution: "Broker Beta",
  };
}

function sampleManual(): ManualRow {
  return {
    id: 3,
    name: "Sample Pension",
    category: "pillar2",
    isLiability: false,
    amount: "80",
    currency: "CHF",
    ownerId: 1,
    notes: "note",
    institution: "Fund Alpha",
    amountBase: "80",
    signedBase: "80",
    missingFx: false,
    updatedAt: "2024-06-01T00:00:00Z",
  };
}

describe("undo restore", () => {
  it("reads the previous cash amount and treats zero as a removed balance", () => {
    assert.equal(previousCashAmount([sampleAccount()], FREE_ASSETS_ACCOUNT, "chf"), "40");
    assert.equal(previousCashAmount([sampleAccount()], FREE_ASSETS_ACCOUNT, "USD"), "0");
    assert.equal(isZeroAmount("0"), true);
    assert.equal(isZeroAmount("0,00"), true);
    assert.equal(isZeroAmount("12.5"), false);
  });

  it("restores cash, crypto, manuals, incomes, and expenses through the existing client methods", async () => {
    const calls: string[] = [];
    const client = {
      async setAccountCash(accountKey: string, currency: string, amount: string) {
        calls.push(`cash:${accountKey}:${currency}:${amount}`);
        return { accountKey, currency, amount, updatedAt: "2024-06-02T00:00:00Z" };
      },
      async updateCrypto(id: number) {
        calls.push(`cryptoUpdate:${id}`);
        return {
          id,
          symbol: "BTC",
          name: "Sample Coin",
          quantity: "0.25",
          avgBuyPrice: "100",
          costCurrency: "CHF",
          accountKey: "Wallet",
          walletLabel: "Sample Wallet",
          coingeckoId: null,
          ownerId: 1,
        };
      },
      async setCryptoPrice(symbol: string, price: string, currency: string, date: string) {
        calls.push(`cryptoPrice:${symbol}:${price}:${currency}:${date}`);
      },
      async createCrypto() {
        calls.push("cryptoCreate");
        return {
          id: 8,
          symbol: "BTC",
          name: "Sample Coin",
          quantity: "0.25",
          avgBuyPrice: "100",
          costCurrency: "CHF",
          accountKey: "Wallet",
          walletLabel: "Sample Wallet",
          coingeckoId: null,
          ownerId: 1,
        };
      },
      async updateManualItem(id: number) {
        calls.push(`manualUpdate:${id}`);
        return {
          id,
          name: "Sample Pension",
          category: "pillar2",
          isLiability: false,
          amount: "80",
          currency: "CHF",
          ownerId: 1,
          notes: "note",
          updatedAt: "2024-06-02T00:00:00Z",
        };
      },
      async createManualItem() {
        calls.push("manualCreate");
        return {
          id: 4,
          name: "Sample Pension",
          category: "pillar2",
          isLiability: false,
          amount: "80",
          currency: "CHF",
          ownerId: 1,
          notes: "note",
          updatedAt: "2024-06-02T00:00:00Z",
        };
      },
      async upsertMemberIncome(memberId: number) {
        calls.push(`income:${memberId}`);
        return {
          memberId,
          monthlyGross: "10",
          monthlyNet: "8",
          monthlyAllowance: "0",
          salaryMonths: 12,
          annualBonusGross: "0",
          annualBonusNet: "0",
          currency: "CHF",
          updatedAt: "2024-06-02T00:00:00Z",
        };
      },
      async updateExpense(id: number) {
        calls.push(`expenseUpdate:${id}`);
        return {
          id,
          name: "Sample Rent",
          category: "housing",
          amount: "20",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          monthlyNative: "20",
          annualNative: "240",
          amountBase: "20",
          monthlyBase: "20",
          annualBase: "240",
          missingFx: false,
        };
      },
      async createExpense() {
        calls.push("expenseCreate");
        return {
          id: 9,
          name: "Sample Rent",
          category: "housing",
          amount: "20",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          monthlyNative: "20",
          annualNative: "240",
          amountBase: "20",
          monthlyBase: "20",
          annualBase: "240",
          missingFx: false,
        };
      },
    };

    const actions: UndoAction[] = [
      { type: "cash", accountKey: FREE_ASSETS_ACCOUNT, currency: "CHF", previousAmount: "40" },
      { type: "cryptoUpdate", id: 7, previous: cryptoToInput(sampleCrypto()) },
      {
        type: "cryptoDelete",
        previous: cryptoToInput(sampleCrypto()),
      },
      { type: "manualUpdate", id: 3, previous: manualToInput(sampleManual()) },
      { type: "manualDelete", previous: manualToInput(sampleManual()) },
      {
        type: "income",
        rows: incomeUndoRows(
          [
            {
              memberId: 1,
              input: {
                monthlyGross: "12",
                monthlyNet: "9",
                salaryMonths: 12,
                annualBonusGross: "0",
                annualBonusNet: "0",
                currency: "CHF",
              },
            },
          ],
          [
            {
              memberId: 1,
              monthlyGross: "10",
              monthlyNet: "8",
              monthlyAllowance: "0",
              salaryMonths: 12,
              annualBonusGross: "0",
              annualBonusNet: "0",
              currency: "CHF",
              updatedAt: "2024-06-01T00:00:00Z",
            },
          ],
        ),
      },
      {
        type: "expenseUpdate",
        id: 5,
        previous: expenseToInput({
          id: 5,
          name: "Sample Rent",
          category: "housing",
          amount: "20",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          monthlyNative: "20",
          annualNative: "240",
          amountBase: "20",
          monthlyBase: "20",
          annualBase: "240",
          missingFx: false,
        }),
      },
      {
        type: "expenseDelete",
        previous: expenseToInput({
          id: 5,
          name: "Sample Rent",
          category: "housing",
          amount: "20",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          monthlyNative: "20",
          annualNative: "240",
          amountBase: "20",
          monthlyBase: "20",
          annualBase: "240",
          missingFx: false,
        }),
      },
    ];

    for (const action of actions) {
      await restoreUndo(client as unknown as LedgerClient, action);
    }

    assert.deepEqual(calls, [
      `cash:${FREE_ASSETS_ACCOUNT}:CHF:40`,
      "cryptoUpdate:7",
      "cryptoCreate",
      "manualUpdate:3",
      "manualCreate",
      "income:1",
      "expenseUpdate:5",
      "expenseCreate",
    ]);
  });

  it("restores a coin into the wallet account it came from", () => {
    assert.deepEqual(cryptoToInput(sampleCrypto()), {
      symbol: "BTC",
      name: "Sample Coin",
      quantity: "0.25",
      avgBuyPrice: "100",
      costCurrency: "CHF",
      accountKey: "Wallet",
    });
  });

  it("skips income undo when no previous income was stored", () => {
    const rows = incomeUndoRows(
      [
        {
          memberId: 2,
          input: {
            monthlyGross: "12",
            monthlyNet: "9",
            salaryMonths: 12,
          },
        },
      ],
      [],
    );
    assert.deepEqual(rows, []);
  });

  it("brings back savings, taxes, and dated amounts as they were", async () => {
    const calls: unknown[][] = [];
    const client = new Proxy({} as LedgerClient, {
      get: (_target, method) => async (...args: unknown[]) => void calls.push([method, ...args]),
    });
    const previous = allocationToInput({
      id: 4,
      name: "Sample Plan",
      category: "pillar3a",
      amount: "300",
      currency: "CHF",
      frequency: "monthly",
      ownerId: null,
      notes: "Note",
      monthlyNative: "300",
      annualNative: "3600",
      amountBase: "300",
      monthlyBase: "300",
      annualBase: "3600",
      missingFx: false,
      splits: [{ memberId: 1, amount: "300", monthlyNative: "300", amountBase: "300", monthlyBase: "300" }],
    });
    assert.deepEqual(previous.splits, [{ memberId: 1, amount: "300" }]);
    const entry = { currency: "CHF", validFrom: "2024-02-01", amount: "50" };

    await restoreUndo(client, { type: "allocationUpdate", kind: "saving", id: 4, previous });
    await restoreUndo(client, { type: "allocationDelete", kind: "saving", previous });
    await restoreUndo(client, { type: "allocationUpdate", kind: "tax", id: 5, previous });
    await restoreUndo(client, { type: "allocationDelete", kind: "tax", previous });
    await restoreUndo(client, { type: "cashEntry", accountKey: "Sample", previous: entry });
    await restoreUndo(client, { type: "pillar2Entry", accountKey: "Fund", year: 2024, previousChf: "900" });

    assert.deepEqual(calls, [
      ["updateSaving", 4, previous],
      ["createSaving", previous],
      ["updateTax", 5, previous],
      ["createTax", previous],
      ["saveCashEntry", "Sample", entry],
      ["upsertPillar2Entry", "Fund", 2024, "900"],
    ]);
  });

  it("surfaces restore failures from the client", async () => {
    const client = {
      setAccountCash: () => Promise.reject({ code: "database", detail: "" }),
    } as unknown as LedgerClient;
    await assert.rejects(
      restoreUndo(client, {
        type: "cash",
        accountKey: FREE_ASSETS_ACCOUNT,
        currency: "CHF",
        previousAmount: "40",
      }),
      (err: unknown) => typeof err === "object" && err !== null && "code" in err,
    );
  });
});
