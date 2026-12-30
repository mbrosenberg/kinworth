import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { filterDashboardForOwner } from "./portfolio";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type Dashboard } from "./types";

function sampleDashboard(): Dashboard {
  return {
    scope: null,
    headline: {
      cashBalanceChf: "60",
      investedCost: "70",
      cashPlusCost: "130",
      marketValue: "80",
      unrealizedPnl: "10",
      portfolioValue: "140",
      realizedPnl: "0",
      dividends: "0",
      interest: "0",
      buys: "70",
      sells: "0",
      transactionCount: 2,
      fxCount: 0,
      pricesComplete: true,
      figuresIncomplete: false,
      baseCurrency: "CHF",
      cashLines: [],
      cashTotalBase: "60",
      pricesAsOf: "2024-06-01",
      fxAsOf: "2024-06-01",
      missingFx: false,
      manualAssetsTotal: "0",
      liabilitiesTotal: "0",
    },
    accounts: [
      {
        key: FREE_ASSETS_ACCOUNT,
        kind: "broker",
        name: "Person A brokerage",
        cashBalanceChf: "40",
        cashUpdatedAt: "2024-06-01T00:00:00Z",
        investedCost: "50",
        marketValue: "55",
        unrealizedPnl: "5",
        realizedPnl: "0",
        dividends: "0",
        interest: "0",
        transactionCount: 1,
        pricesComplete: true,
        cashLines: [{ currency: "CHF", amount: "40", amountBase: "40", updatedAt: "2024-06-01T00:00:00Z", missingFx: false }],
        cashTotalBase: "40",
        ownerId: 1,
        institution: "Broker Beta",
        category: "free_assets",
      },
      {
        key: PILLAR_3A_ACCOUNT,
        kind: "broker",
        name: PILLAR_3A_ACCOUNT,
        cashBalanceChf: "20",
        cashUpdatedAt: "2024-06-01T00:00:00Z",
        investedCost: "20",
        marketValue: "25",
        unrealizedPnl: "5",
        realizedPnl: "0",
        dividends: "0",
        interest: "0",
        transactionCount: 1,
        pricesComplete: true,
        cashLines: [{ currency: "CHF", amount: "20", amountBase: "20", updatedAt: "2024-06-01T00:00:00Z", missingFx: false }],
        cashTotalBase: "20",
        ownerId: 2,
        institution: "Broker Beta",
        category: "pillar3a",
      },
    ],
    holdings: [
      {
        accountKey: FREE_ASSETS_ACCOUNT,
        isin: "IE00SYNTH001",
        securityName: "Sample Equity ETF",
        shares: "2",
        costBasisChf: "50",
        costBasis: "50",
        realizedPnlChf: "0",
        realizedPnl: "0",
        dividendsChf: "0",
        dividends: "0",
        figuresIncomplete: false,
        closed: false,
        price: "27.5",
        priceCurrency: "CHF",
        priceAsOf: "2024-06-01",
        priceSource: "manual",
        marketValue: "55",
        unrealizedPnl: "5",
        missingPrice: false,
        missingFx: false,
        ownerId: 1,
      },
      {
        accountKey: PILLAR_3A_ACCOUNT,
        isin: "IE00SYNTH002",
        securityName: "Sample Bond ETF",
        shares: "1",
        costBasisChf: "20",
        costBasis: "20",
        realizedPnlChf: "0",
        realizedPnl: "0",
        dividendsChf: "0",
        dividends: "0",
        figuresIncomplete: false,
        closed: false,
        price: "25",
        priceCurrency: "CHF",
        priceAsOf: "2024-06-01",
        priceSource: "manual",
        marketValue: "25",
        unrealizedPnl: "5",
        missingPrice: false,
        missingFx: false,
        ownerId: 2,
      },
    ],
    crypto: [],
    manuals: [],
    familyMembers: [
      { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
      { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
      { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
    ],
    owners: [
      { ownerId: 1, name: "Person A", kind: "person", netWorth: "95", sharePct: "67.857142" },
      { ownerId: 2, name: "Person B", kind: "person", netWorth: "45", sharePct: "32.142857" },
    ],
    unpricedOpenCount: 0,
    hasTransactions: true,
  };
}

describe("per-person wealth filter", () => {
  it("keeps only one person's accounts, holdings, and totals", () => {
    const filtered = filterDashboardForOwner(sampleDashboard(), 1);
    assert.equal(filtered.accounts.length, 1);
    assert.equal(filtered.accounts[0]?.institution, "Broker Beta");
    assert.equal(filtered.accounts[0]?.ownerId, 1);
    assert.equal(filtered.holdings.length, 1);
    assert.equal(filtered.holdings[0]?.isin, "IE00SYNTH001");
    assert.equal(filtered.headline.cashTotalBase, "40");
    assert.equal(filtered.headline.marketValue, "55");
    assert.equal(filtered.headline.unrealizedPnl, "5");
    assert.equal(filtered.headline.portfolioValue, "95");
    assert.equal(filtered.owners.length, 1);
    assert.equal(filtered.owners[0]?.name, "Person A");
  });
});
