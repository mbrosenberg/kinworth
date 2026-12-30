import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { cryptoRowForQuery, filterDashboardForOwner } from "./portfolio";
import { accountPositions, accountTotalValue, groupPillars, openHoldings, wealthBuckets, wealthTotals } from "./pillars";
import {
  FREE_ASSETS_ACCOUNT,
  PILLAR_3A_ACCOUNT,
  type AccountKind,
  type AccountSnapshot,
  type Dashboard,
} from "./types";

function sampleDashboard(): Dashboard {
  return {
    scope: null,
    headline: {
      cashBalanceChf: "90",
      investedCost: "70",
      cashPlusCost: "160",
      marketValue: "80",
      unrealizedPnl: "10",
      portfolioValue: "255",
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
      cashTotalBase: "90",
      pricesAsOf: "2024-06-01",
      fxAsOf: "2024-06-01",
      missingFx: false,
      manualAssetsTotal: "220",
      liabilitiesTotal: "50",
    },
    accounts: [
      {
        key: FREE_ASSETS_ACCOUNT,
        kind: "broker",
        name: "Sample Brokerage",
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
        name: "Sample Pillar 3a",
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
      {
        key: "Joint Savings",
        kind: "cash",
        name: "Joint Savings",
        cashBalanceChf: "30",
        cashUpdatedAt: "2024-06-01T00:00:00Z",
        investedCost: "0",
        marketValue: "0",
        unrealizedPnl: "0",
        realizedPnl: "0",
        dividends: "0",
        interest: "0",
        transactionCount: 0,
        pricesComplete: true,
        cashLines: [{ currency: "CHF", amount: "30", amountBase: "30", updatedAt: "2024-06-01T00:00:00Z", missingFx: false }],
        cashTotalBase: "30",
        ownerId: 3,
        institution: "Bank Alpha",
        category: "free_assets",
      },
      {
        key: "Wallet",
        kind: "crypto",
        name: "Sample Wallet",
        cashBalanceChf: "0",
        cashUpdatedAt: null,
        investedCost: "10",
        marketValue: "12",
        unrealizedPnl: "2",
        realizedPnl: "0",
        dividends: "0",
        interest: "0",
        transactionCount: 0,
        pricesComplete: true,
        cashLines: [],
        cashTotalBase: "0",
        ownerId: 1,
        category: "free_assets",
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
    crypto: [
      {
        id: 1,
        symbol: "BTC",
        name: "Bitcoin",
        walletLabel: "Sample Wallet",
        accountKey: "Wallet",
        quantity: "0.1",
        avgBuyPrice: "100",
        costCurrency: "CHF",
        costBasis: "10",
        price: "120",
        priceCurrency: "CHF",
        priceAsOf: "2024-06-01",
        priceSource: "manual",
        marketValue: "12",
        unrealizedPnl: "2",
        missingPrice: false,
        missingFx: false,
        ownerId: 1,
      },
    ],
    manuals: [
      {
        id: 1,
        name: "Sample Pension",
        category: "pillar2",
        isLiability: false,
        amount: "80",
        currency: "CHF",
        ownerId: 1,
        notes: null,
        amountBase: "80",
        signedBase: "80",
        missingFx: false,
        updatedAt: "2024-06-01T00:00:00Z",
      },
      {
        id: 2,
        name: "Sample Residence",
        category: "real_estate",
        isLiability: false,
        amount: "140",
        currency: "CHF",
        ownerId: 3,
        notes: null,
        amountBase: "140",
        signedBase: "140",
        missingFx: false,
        updatedAt: "2024-06-01T00:00:00Z",
      },
      {
        id: 3,
        name: "Sample Mortgage",
        category: "mortgage",
        isLiability: true,
        amount: "50",
        currency: "CHF",
        ownerId: 3,
        notes: null,
        amountBase: "50",
        signedBase: "-50",
        missingFx: false,
        updatedAt: "2024-06-01T00:00:00Z",
      },
    ],
    familyMembers: [
      { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
      { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
      { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
    ],
    owners: [],
    unpricedOpenCount: 0,
    hasTransactions: true,
  };
}

describe("three-pillar grouping", () => {
  it("splits cash and investments across Free Assets, Pillar 3a, and Pillar 2", () => {
    const groups = groupPillars(sampleDashboard());
    const free = groups.find((group) => group.id === "free");
    const pillar3a = groups.find((group) => group.id === "pillar3a");
    const pillar2 = groups.find((group) => group.id === "pillar2");
    assert.ok(free);
    assert.ok(pillar3a);
    assert.ok(pillar2);
    assert.equal(free.cashTotal, "70");
    assert.equal(free.investedTotal, "67");
    assert.equal(free.total, "137");
    assert.equal(pillar3a.cashTotal, "20");
    assert.equal(pillar3a.investedTotal, "25");
    assert.equal(pillar3a.total, "45");
    assert.equal(pillar2.investedTotal, "80");
    assert.equal(pillar2.total, "80");
    assert.ok(free.cash.some((row) => row.name === "Joint Savings"));
    assert.ok(free.investments.some((row) => row.kind === "crypto"));
    assert.ok(pillar2.investments.some((row) => row.name === "Sample Pension"));
  });

  it("computes total wealth, pension exclusions, and availability", () => {
    const totals = wealthTotals(sampleDashboard());
    assert.equal(totals.freeAssets, "137");
    assert.equal(totals.pillar3a, "45");
    assert.equal(totals.pillar2, "80");
    assert.equal(totals.realEstateNet, "90");
    assert.equal(totals.totalWealth, "352");
    assert.equal(totals.withoutPillar2, "272");
    assert.equal(totals.withoutPillar2And3a, "227");
    assert.equal(totals.freeAvailable, "227");
    assert.equal(totals.tiedPension, "125");
  });

  it("respects the owner filter when grouping pillars", () => {
    const filtered = filterDashboardForOwner(sampleDashboard(), 1);
    const totals = wealthTotals(filtered);
    assert.equal(totals.freeAssets, "107");
    assert.equal(totals.pillar3a, "0");
    assert.equal(totals.pillar2, "80");
    assert.equal(totals.realEstateNet, "0");
    const holdings = openHoldings(filtered);
    assert.ok(holdings.every((row) => row.ownerId === 1));
    assert.ok(holdings.some((row) => row.instrument === "IE00SYNTH001"));
    assert.equal(
      holdings.some((row) => row.instrument === "IE00SYNTH002"),
      false,
    );
  });

  it("puts bank accounts and depots into the pillar stored on the account", () => {
    const dashboard = sampleDashboard();
    dashboard.accounts.push(
      pillarAccount("Pillar 3a account", "cash", "pillar3a", 1, "300", "0"),
      pillarAccount("Vested benefits", "cash", "pillar2", 1, "200", "0"),
      pillarAccount("Pension depot", "broker", "pillar2", 2, "60", "22"),
      pillarAccount("Legacy account", "cash", "cash", 2, "5", "0"),
    );
    const groups = groupPillars(dashboard);
    const free = groups.find((group) => group.id === "free");
    const pillar3a = groups.find((group) => group.id === "pillar3a");
    const pillar2 = groups.find((group) => group.id === "pillar2");
    assert.ok(free);
    assert.ok(pillar3a);
    assert.ok(pillar2);

    // The legacy category of a bank account counts as free assets.
    assert.equal(free.total, "142");
    assert.ok(free.cash.some((row) => row.name === "Legacy account"));
    assert.equal(pillar3a.cashTotal, "320");
    assert.equal(pillar3a.total, "345");
    assert.ok(pillar3a.cash.some((row) => row.name === "Pillar 3a account" && row.kind === "cash"));

    // Pillar 2 adds accounts, depots, and manual items. Each amount is counted once.
    assert.equal(pillar2.cashTotal, "260");
    assert.equal(pillar2.investedTotal, "102");
    assert.equal(pillar2.total, "362");
    assert.deepEqual(
      pillar2.cash.map((row) => row.name),
      ["Vested benefits", "Pension depot"],
    );
    assert.deepEqual(
      pillar2.investments.map((row) => row.name),
      ["Pension depot", "Sample Pension"],
    );

    const totals = wealthTotals(dashboard);
    assert.equal(totals.freeAssets, "142");
    assert.equal(totals.pillar3a, "345");
    assert.equal(totals.pillar2, "362");
    assert.equal(totals.totalWealth, "939");
    assert.equal(totals.tiedPension, "707");

    const personA = wealthTotals(filterDashboardForOwner(dashboard, 1));
    assert.equal(personA.pillar3a, "300");
    assert.equal(personA.pillar2, "280");
    const personB = wealthTotals(filterDashboardForOwner(dashboard, 2));
    assert.equal(personB.freeAssets, "5");
    assert.equal(personB.pillar3a, "45");
    assert.equal(personB.pillar2, "82");

    const pillarCash = openHoldings(dashboard).find(
      (row) => row.kind === "cash" && row.accountKey === "Vested benefits",
    );
    assert.equal(pillarCash?.pillar, "pillar2");
  });

  it("treats a crypto wallet as one free-assets account with its own owner", () => {
    const dashboard = sampleDashboard();
    dashboard.accounts.push({
      ...pillarAccount("Second wallet", "crypto", "free_assets", 2, "0", "30"),
      cashLines: [],
    });
    dashboard.crypto.push({
      ...dashboard.crypto[0]!,
      id: 2,
      symbol: "ETH",
      name: "Ethereum",
      walletLabel: "Second wallet",
      accountKey: "Second wallet",
      marketValue: "30",
      ownerId: 2,
    });
    dashboard.accounts.push({
      ...pillarAccount("Empty wallet", "crypto", "free_assets", 1, "0", "0"),
      cashLines: [],
    });
    const free = groupPillars(dashboard).find((group) => group.id === "free");
    assert.ok(free);
    const wallets = free.investments.filter((row) => row.kind === "crypto");
    assert.deepEqual(
      wallets.map((row) => [row.accountKey, row.ownerId, row.value]),
      [
        ["Wallet", 1, "12"],
        ["Second wallet", 2, "30"],
        ["Empty wallet", 1, "0"],
      ],
    );
    assert.equal(free.total, "167");
    const second = wallets[1]!;
    assert.deepEqual(
      accountPositions(dashboard, second).map((row) => row.ticker),
      ["ETH"],
    );
    assert.deepEqual(accountPositions(dashboard, wallets[2]!), []);

    const personB = filterDashboardForOwner(dashboard, 2);
    assert.deepEqual(
      personB.accounts.filter((account) => account.kind === "crypto").map((account) => account.key),
      ["Second wallet"],
    );
    assert.deepEqual(
      personB.crypto.map((row) => row.symbol),
      ["ETH"],
    );
    assert.equal(wealthTotals(personB).freeAssets, "30");
  });

  it("scopes account positions and totals to the clicked cash or investments row", () => {
    const dashboard = sampleDashboard();
    const groups = groupPillars(dashboard);
    const cashRow = groups[0]?.cash.find((row) => row.accountKey === FREE_ASSETS_ACCOUNT);
    const investRow = groups[0]?.investments.find((row) => row.accountKey === FREE_ASSETS_ACCOUNT);
    assert.ok(cashRow);
    assert.ok(investRow);
    assert.equal(accountTotalValue(cashRow), "40");
    assert.equal(accountTotalValue(investRow), "55");
    assert.deepEqual(
      accountPositions(dashboard, cashRow).map((row) => row.kind),
      ["cash"],
    );
    assert.deepEqual(
      accountPositions(dashboard, investRow).map((row) => row.kind),
      ["security"],
    );
  });

  it("keeps drawer positions inside the clicked account, pillar, and asset class", () => {
    const dashboard = isolationDashboard();
    const groups = groupPillars(dashboard);
    const free = groups.find((group) => group.id === "free");
    const pillar3a = groups.find((group) => group.id === "pillar3a");
    assert.ok(free);
    assert.ok(pillar3a);
    const freeCash = free.cash.find((row) => row.accountKey === FREE_ASSETS_ACCOUNT);
    const freeInvest = free.investments.find((row) => row.accountKey === FREE_ASSETS_ACCOUNT);
    const depotInvest = free.investments.find((row) => row.accountKey === "Named Depot");
    const cryptoRow = free.investments.find((row) => row.kind === "crypto");
    const pillarCash = pillar3a.cash.find((row) => row.accountKey === PILLAR_3A_ACCOUNT);
    const pillarInvest = pillar3a.investments.find((row) => row.accountKey === PILLAR_3A_ACCOUNT);
    assert.ok(freeCash);
    assert.ok(freeInvest);
    assert.ok(depotInvest);
    assert.ok(cryptoRow);
    assert.ok(pillarCash);
    assert.ok(pillarInvest);

    const freeCashPositions = accountPositions(dashboard, freeCash);
    assert.deepEqual(
      freeCashPositions.map((row) => row.kind),
      ["cash"],
    );
    assert.ok(freeCashPositions.every((row) => row.accountKey === FREE_ASSETS_ACCOUNT));
    assert.equal(accountTotalValue(freeCash), freeCash.value);

    const freeInvestPositions = accountPositions(dashboard, freeInvest);
    assert.deepEqual(
      freeInvestPositions.map((row) => row.instrument),
      ["IE00SYNTH001"],
    );
    assert.ok(freeInvestPositions.every((row) => row.kind === "security" && row.accountKey === FREE_ASSETS_ACCOUNT));
    assert.equal(accountTotalValue(freeInvest), freeInvest.value);

    const depotPositions = accountPositions(dashboard, depotInvest);
    assert.deepEqual(
      depotPositions.map((row) => row.instrument),
      ["IE00SYNTH003"],
    );
    assert.ok(depotPositions.every((row) => row.accountKey === "Named Depot"));

    const pillarInvestPositions = accountPositions(dashboard, pillarInvest);
    assert.deepEqual(
      pillarInvestPositions.map((row) => row.instrument),
      ["IE00SYNTH002"],
    );
    assert.ok(
      pillarInvestPositions.every((row) => row.kind === "security" && row.accountKey === PILLAR_3A_ACCOUNT),
    );
    assert.equal(accountTotalValue(pillarInvest), pillarInvest.value);

    const pillarCashPositions = accountPositions(dashboard, pillarCash);
    assert.ok(pillarCashPositions.every((row) => row.kind === "cash" && row.accountKey === PILLAR_3A_ACCOUNT));

    const cryptoPositions = accountPositions(dashboard, cryptoRow);
    assert.deepEqual(
      cryptoPositions.map((row) => row.kind),
      ["crypto"],
    );
    assert.deepEqual(
      cryptoPositions.map((row) => row.name),
      ["Bitcoin"],
    );
    assert.equal(accountTotalValue(cryptoRow), cryptoRow.value);
  });
});

describe("wealth home buckets", () => {
  it("splits free investments, pensions, cash reserves, and property", () => {
    const dashboard = sampleDashboard();
    const buckets = wealthBuckets(dashboard);
    assert.deepEqual(
      buckets.map((bucket) => bucket.id),
      ["freeInvestments", "pillar3a", "pillar2", "reserves", "property"],
    );
    const totals = wealthTotals(dashboard);
    assert.equal(buckets.find((bucket) => bucket.id === "pillar3a")?.value, totals.pillar3a);
    assert.equal(buckets.find((bucket) => bucket.id === "pillar2")?.value, totals.pillar2);
    assert.equal(buckets.find((bucket) => bucket.id === "property")?.value, totals.realEstateNet);
  });
});

describe("unknown values in the wealth totals", () => {
  it("leaves a pillar empty instead of zero when none of its rows has a value", () => {
    const dashboard = sampleDashboard();
    for (const account of dashboard.accounts) {
      if (account.key === PILLAR_3A_ACCOUNT) {
        account.marketValue = null;
        account.cashLines = [];
        account.cashTotalBase = "0";
      }
    }
    const pillar3a = groupPillars(dashboard).find((group) => group.id === "pillar3a");
    assert.ok(pillar3a);
    assert.equal(pillar3a.cash.length, 0);
    assert.equal(pillar3a.cashTotal, "0");
    assert.equal(pillar3a.investedTotal, null);
    assert.equal(pillar3a.total, null, "an empty cash bucket must not stand in as a value");

    const totals = wealthTotals(dashboard);
    assert.equal(totals.pillar3a, null);
    assert.equal(totals.freeAssets, "137");
    assert.equal(totals.pillar2, "80");
    assert.equal(totals.totalWealth, "307", "the valued pillars still add up");
    assert.equal(totals.withoutPillar2, "227");
    assert.equal(totals.withoutPillar2And3a, null);
    assert.equal(totals.tiedPension, "80");
  });

  it("keeps a stored manual pillar 2 item in pillar 2 totals", () => {
    const dashboard = sampleDashboard();
    const pension = dashboard.manuals.find((item) => item.category === "pillar2");
    assert.ok(pension);
    const totals = wealthTotals(dashboard);
    assert.equal(totals.pillar2, pension.amountBase);
    const group = groupPillars(dashboard).find((item) => item.id === "pillar2");
    assert.ok(group);
    assert.equal(group.investments.some((row) => row.manualId === pension.id), true);
  });

  it("keeps a pillar without any row at zero", () => {
    const dashboard = sampleDashboard();
    dashboard.manuals = dashboard.manuals.filter((item) => item.category !== "pillar2");
    const totals = wealthTotals(dashboard);
    assert.equal(totals.pillar2, "0");
    assert.equal(totals.totalWealth, "272");
  });

  it("leaves every net total empty while a liability has no CHF value", () => {
    const dashboard = sampleDashboard();
    dashboard.manuals.push({
      id: 4,
      name: "Sample Foreign Loan",
      category: "debt",
      isLiability: true,
      amount: "30",
      currency: "GBP",
      ownerId: 3,
      notes: null,
      amountBase: null,
      signedBase: null,
      missingFx: true,
      updatedAt: "2024-06-01T00:00:00Z",
    });
    const totals = wealthTotals(dashboard);
    assert.equal(totals.liabilityUnvalued, true);
    assert.equal(wealthTotals(sampleDashboard()).liabilityUnvalued, false);
    assert.equal(totals.realEstateNet, null);
    assert.equal(totals.totalWealth, null, "gross assets must not be shown as total wealth");
    assert.equal(totals.withoutPillar2, null);
    assert.equal(totals.withoutPillar2And3a, null);
    assert.equal(totals.freeAvailable, null);
    assert.equal(totals.freeAssets, "137");
    assert.equal(totals.tiedPension, "125");

    const household = filterDashboardForOwner(dashboard, 3);
    assert.equal(household.headline.portfolioValue, null);
    assert.equal(household.headline.liabilitiesTotal, "50");
    assert.equal(household.headline.missingFx, true);

    const person = filterDashboardForOwner(dashboard, 1);
    assert.notEqual(person.headline.portfolioValue, null, "another owner's debt does not affect this person");
  });

  it("subtracts converted liabilities from an owner's net worth", () => {
    const joint = filterDashboardForOwner(sampleDashboard(), 3);
    assert.equal(joint.headline.manualAssetsTotal, "140");
    assert.equal(joint.headline.liabilitiesTotal, "50");
    assert.equal(joint.headline.portfolioValue, "120");
  });
});

describe("one coin held by two people in wallets with the same name", () => {
  // Each person has an own wallet account. Both wallets carry the same display name.
  function sharedWalletDashboard(): Dashboard {
    const dashboard = sampleDashboard();
    const first = dashboard.crypto[0];
    const wallet = dashboard.accounts.find((account) => account.kind === "crypto");
    assert.ok(first);
    assert.ok(wallet);
    dashboard.accounts.push({
      ...wallet,
      key: "Wallet (2)",
      ownerId: 2,
      investedCost: "30",
      marketValue: "36",
      unrealizedPnl: "6",
    });
    dashboard.crypto.push({
      ...first,
      id: 2,
      accountKey: "Wallet (2)",
      ownerId: 2,
      quantity: "0.3",
      marketValue: "36",
      costBasis: "30",
      unrealizedPnl: "6",
    });
    return dashboard;
  }

  it("keeps a separate wallet row and position list per owner", () => {
    const dashboard = sharedWalletDashboard();
    const free = groupPillars(dashboard).find((group) => group.id === "free");
    assert.ok(free);
    const wallets = free.investments.filter((row) => row.kind === "crypto");
    assert.deepEqual(
      wallets.map((row) => [row.ownerId, row.value]),
      [
        [1, "12"],
        [2, "36"],
      ],
    );
    for (const wallet of wallets) {
      const positions = accountPositions(dashboard, wallet);
      assert.equal(positions.length, 1);
      assert.equal(positions[0]?.marketValue, wallet.value);
    }
    assert.equal(filterDashboardForOwner(dashboard, 2).crypto.length, 1);
    assert.equal(wealthTotals(filterDashboardForOwner(dashboard, 2)).freeAssets, "36");
  });

  it("finds the holding of a detail by id, not by symbol", () => {
    const dashboard = sharedWalletDashboard();
    const second = cryptoRowForQuery(dashboard.crypto, { kind: "crypto", accountKey: "Wallet (2)", instrument: "2" });
    assert.equal(second?.ownerId, 2);
    assert.equal(second?.quantity, "0.3");
    assert.equal(
      cryptoRowForQuery(dashboard.crypto, { kind: "crypto", accountKey: "Wallet", instrument: "BTC" }),
      undefined,
    );
    assert.equal(
      cryptoRowForQuery(dashboard.crypto, { kind: "security", accountKey: FREE_ASSETS_ACCOUNT, instrument: "2" }),
      undefined,
    );
    assert.equal(cryptoRowForQuery(dashboard.crypto, null), undefined);
  });
});

function isolationDashboard(): Dashboard {
  const dashboard = sampleDashboard();
  const free = dashboard.accounts.find((account) => account.key === FREE_ASSETS_ACCOUNT);
  const pillar = dashboard.accounts.find((account) => account.key === PILLAR_3A_ACCOUNT);
  assert.ok(free);
  assert.ok(pillar);
  free.ownerId = 1;
  pillar.ownerId = 1;
  pillar.institution = "Broker Beta";
  dashboard.accounts.push({
    key: "Named Depot",
    kind: "broker",
    name: "Sample Depot",
    cashBalanceChf: "0",
    cashUpdatedAt: null,
    investedCost: "30",
    marketValue: "33",
    unrealizedPnl: "3",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 1,
    pricesComplete: true,
    cashLines: [],
    cashTotalBase: "0",
    ownerId: 1,
    institution: "Broker Beta",
    category: "free_assets",
  });
  dashboard.holdings.push({
    accountKey: "Named Depot",
    isin: "IE00SYNTH003",
    securityName: "Sample World ETF",
    shares: "3",
    costBasisChf: "30",
    costBasis: "30",
    realizedPnlChf: "0",
    realizedPnl: "0",
    dividendsChf: "0",
    dividends: "0",
    figuresIncomplete: false,
    closed: false,
    price: "11",
    priceCurrency: "CHF",
    priceAsOf: "2024-06-01",
    priceSource: "manual",
    marketValue: "33",
    unrealizedPnl: "3",
    missingPrice: false,
    missingFx: false,
    ownerId: 1,
  });
  const pillarHolding = dashboard.holdings.find((row) => row.accountKey === PILLAR_3A_ACCOUNT);
  assert.ok(pillarHolding);
  pillarHolding.ownerId = 1;
  return dashboard;
}

function pillarAccount(
  name: string,
  kind: AccountKind,
  category: string,
  ownerId: number,
  cash: string,
  invested: string,
): AccountSnapshot {
  return {
    key: name,
    kind,
    name,
    cashBalanceChf: cash,
    cashUpdatedAt: "2024-06-01T00:00:00Z",
    investedCost: invested,
    marketValue: invested,
    unrealizedPnl: "0",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 0,
    pricesComplete: true,
    cashLines:
      cash === "0"
        ? []
        : [{ currency: "CHF", amount: cash, amountBase: cash, updatedAt: "2024-06-01T00:00:00Z", missingFx: false }],
    cashTotalBase: cash,
    ownerId,
    institution: "Bank Alpha",
    category,
  };
}
