import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { AccountDrawer } from "./components/AccountDrawer";
import { DepotHistoryPanel } from "./components/DepotHistoryPanel";
import { Header } from "./components/Header";
import { HistoryView } from "./components/HistoryView";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { groupPillars, wealthTotals } from "./pillars";
import { ThemeProvider } from "./theme";
import { FREE_ASSETS_ACCOUNT, type Dashboard, type DepotHistory, type NetWorthSnapshot } from "./types";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

function point(date: string, total: string): NetWorthSnapshot {
  return {
    snapshotDate: date,
    baseCurrency: "CHF",
    ownerId: null,
    totalNetWorth: total,
    investedAssets: total,
    cashTotal: "0",
    cryptoTotal: "0",
    unrealizedPnl: "0",
    recordedAt: `${date}T22:30:00Z`,
    manualAssets: "0",
    liabilities: "0",
    freeAssets: total,
    pillar3a: "0",
    pillar2: "0",
    isMonthlyCheckin: false,
    checkinNote: null,
    source: "auto",
  };
}

function depot(partial: Partial<DepotHistory> = {}): DepotHistory {
  return {
    range: "1Y",
    category: "all",
    accountId: null,
    accountKey: null,
    ownerId: null,
    asOf: "2026-12-21",
    points: [
      {
        date: "2025-12-21",
        marketValueChf: "1000",
        investedCapitalChf: "800",
        unrealizedPnlChf: "200",
        returnPct: "25",
      },
      {
        date: "2026-12-21",
        marketValueChf: "1200",
        investedCapitalChf: "800",
        unrealizedPnlChf: "400",
        returnPct: "50",
      },
    ],
    summary: {
      marketValueChf: "1200",
      investedCapitalChf: "800",
      unrealizedPnlChf: "400",
      returnPct: "50",
    },
    coverage: {
      historicalFetched: true,
      marketSeriesCount: 1,
      fallbackCount: 1,
      fallbackPositions: [{ isin: "TEST00000001", name: "Synthetic Pension" }],
    },
    accounts: [
      { id: 1, key: "free-etf", name: "ETF", category: "free_assets", ownerId: 1, institution: "Broker Alpha" },
      { id: 2, key: "pension-etf", name: "ETF", category: "pillar3a", ownerId: 2, institution: "Broker Alpha" },
    ],
    ...partial,
  };
}

const historyPoints = [point("2026-06-01", "1000"), point("2026-12-21", "1400")];
const historyProps = {
  points: historyPoints,
  wealth: { points: historyPoints, gaps: [] },
  totals: null,
  status: null,
  baseCurrency: "CHF",
  pendingMark: false,
  pendingImport: false,
  depotFilters: { range: "1Y", category: "all", accountKey: null, ownerId: null },
  onImport: () => undefined,
  onMarkMonthly: () => undefined,
};

function sampleDashboard(): Dashboard {
  return {
    scope: null,
    headline: {
      cashBalanceChf: "0",
      investedCost: "50",
      cashPlusCost: "50",
      marketValue: "55",
      unrealizedPnl: "5",
      portfolioValue: "55",
      realizedPnl: "0",
      dividends: "0",
      interest: "0",
      buys: "50",
      sells: "0",
      transactionCount: 1,
      fxCount: 0,
      pricesComplete: true,
      figuresIncomplete: false,
      baseCurrency: "CHF",
      cashLines: [],
      cashTotalBase: "0",
      pricesAsOf: "2026-12-21",
      fxAsOf: "2026-12-21",
      missingFx: false,
      manualAssetsTotal: "0",
      liabilitiesTotal: "0",
    },
    accounts: [
      {
        key: FREE_ASSETS_ACCOUNT,
        kind: "broker",
        name: "ETF",
        cashBalanceChf: "0",
        cashUpdatedAt: null,
        investedCost: "50",
        marketValue: "55",
        unrealizedPnl: "5",
        realizedPnl: "0",
        dividends: "0",
        interest: "0",
        transactionCount: 1,
        pricesComplete: true,
        cashLines: [],
        cashTotalBase: "0",
        ownerId: 1,
        institution: "Broker Alpha",
        category: "free_assets",
      },
    ],
    holdings: [
      {
        accountKey: FREE_ASSETS_ACCOUNT,
        isin: "TEST00000001",
        securityName: "Synthetic Equity",
        shares: "1",
        costBasisChf: "50",
        costBasis: "50",
        realizedPnlChf: "0",
        realizedPnl: "0",
        dividendsChf: "0",
        dividends: "0",
        price: "55",
        priceCurrency: "CHF",
        marketValue: "55",
        unrealizedPnl: "5",
        closed: false,
        missingPrice: false,
        missingFx: false,
        figuresIncomplete: false,
        priceAsOf: "2026-12-21",
        priceSource: "manual",
        ownerId: 1,
      },
    ],
    crypto: [],
    manuals: [],
    familyMembers: [
      { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
      { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
    ],
    owners: [],
    hasTransactions: true,
    unpricedOpenCount: 0,
    institutions: [],
  };
}

describe("depot history view", () => {
  it("keeps the wealth timeline as the default series", () => {
    const html = render(createElement(HistoryView, historyProps));
    assert.match(html, new RegExp(de.timeline.title));
    assert.match(html, new RegExp(`aria-pressed="true"[^>]*>${de.depot.seriesWealth}<`));
    assert.doesNotMatch(html, new RegExp(de.depot.empty));
  });

  it("shows depot value, invested capital, the fallback note, and an empty book", () => {
    const html = render(
      createElement(HistoryView, {
        ...historyProps,
        initialSeries: "depots",
        depot: depot(),
      }),
    );
    assert.match(html, new RegExp(de.depot.value));
    assert.match(html, new RegExp(de.depot.invested));
    assert.match(html, /Wertentwicklung \(Zeitraum\)/);
    assert.ok(html.includes(de.depot.performanceHintPeriod));
    assert.match(html, /1&#x27;200\.00/);
    assert.match(html, /\+200\.00/);
    assert.doesNotMatch(html, /Realisiert:/);
    assert.match(html, new RegExp(de.depot.fallback.replace("{names}", "Synthetic Pension")));
    assert.match(html, /Broker Alpha · ETF/);
    assert.match(html, /aria-pressed="true"[^>]*>1J</);
    assert.match(html, /Dez 25/);
    assert.match(html, /Dez 26/);
    assert.match(html, /<svg/);
    const chartMin = Number(html.match(/data-chart-min="([^"]+)"/)?.[1] ?? "-1");
    assert.ok(chartMin >= 0);
    assert.doesNotMatch(html, new RegExp(de.timeline.title));

    const empty = render(
      createElement(HistoryView, {
        ...historyProps,
        initialSeries: "depots",
        depot: depot({ points: [], coverage: { ...depot().coverage, fallbackCount: 0, fallbackPositions: [] } }),
      }),
    );
    assert.match(empty, new RegExp(de.depot.empty));
  });

  it("names fallback positions that have no usable historical series", () => {
    const html = render(
      createElement(DepotHistoryPanel, {
        depot: depot({
          coverage: {
            historicalFetched: true,
            marketSeriesCount: 0,
            fallbackCount: 2,
            fallbackPositions: [
              { isin: "XX0000000001", name: "Synthetic Equity" },
              { isin: "XX0000000002", name: "Synthetic Pension" },
            ],
          },
        }),
        filters: { range: "1Y", category: "all", accountKey: null, ownerId: null },
        baseCurrency: "CHF",
      }),
    );
    assert.match(
      html,
      new RegExp(de.depot.fallback.replace("{names}", "Synthetic Equity, Synthetic Pension")),
    );
    assert.match(html, /role="note"/);
  });

  it("does not render a previous range while the matching series is still loading", () => {
    const html = render(
      createElement(DepotHistoryPanel, {
        depot: depot({ range: "1Y" }),
        filters: { range: "1M", category: "all", accountKey: null, ownerId: null },
        baseCurrency: "CHF",
        loading: true,
      }),
    );
    assert.match(html, /aria-pressed="true"[^>]*>1M</);
    assert.match(html, new RegExp(de.common.loading));
    assert.doesNotMatch(html, /1&#x27;200\.00/);
  });

  it("keeps household depot pills for every member", () => {
    const html = render(
      createElement(DepotHistoryPanel, {
        depot: depot({ ownerId: null }),
        filters: { range: "1Y", category: "all", accountKey: null, ownerId: null },
        baseCurrency: "CHF",
      }),
    );
    assert.match(html, /Broker Alpha · ETF \(Freies/);
    assert.match(html, /Broker Alpha · ETF \(Säule 3a\)/);
    assert.doesNotMatch(html, new RegExp(de.depot.empty));
  });
});

describe("simplified wealth navigation", () => {
  it("renders only the two primary tabs", () => {
    const html = render(
      createElement(Header, {
        view: "wealth",
        members: sampleDashboard().familyMembers,
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.view.wealth));
    assert.match(html, new RegExp(de.view.cashflow));
    assert.doesNotMatch(html, new RegExp(`>Verlauf<`));
    assert.doesNotMatch(html, new RegExp(`>Positionen<`));
  });

  it("shows a compact Zurich quote-status pill", () => {
    const html = render(
      createElement(Header, {
        view: "wealth",
        members: sampleDashboard().familyMembers,
        personFilter: null,
        pendingRefresh: false,
        lastMarketRefreshAt: "2026-06-10T06:15:00Z",
        cachedQuoteCount: 1,
        fallbackQuoteCount: 0,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.header.profile));
    assert.match(html, /bg-gold/);
  });

  it("shows a depot chart inside a brokerage account drawer", () => {
    const dashboard = sampleDashboard();
    const row = groupPillars(dashboard)[0].investments[0];
    const html = render(
      createElement(AccountDrawer, {
        dashboard,
        row,
        members: dashboard.familyMembers,
        totalWealth: wealthTotals(dashboard).totalWealth,
        depot: depot({ accountKey: FREE_ASSETS_ACCOUNT, range: "1Y", ownerId: 1 }),
        depotFilters: { range: "1Y", category: "all", accountKey: FREE_ASSETS_ACCOUNT, ownerId: 1 },
        onClose: () => undefined,
        onOpenPosition: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.accountDrawer.depotHistory));
    assert.match(html, /aria-pressed="true"[^>]*>1J</);
    assert.ok(html.includes(de.depot.performanceHintPeriod));
    assert.match(html, /<svg/);
    assert.doesNotMatch(html, /pension-etf/);
  });

  it("shows realized gains and dividends under the unrealized KPI", () => {
    const html = render(
      createElement(DepotHistoryPanel, {
        depot: depot({
          summary: {
            ...depot().summary,
            realizedGainChf: "100",
            dividendsChf: "5",
          },
        }),
        filters: { range: "1Y", category: "all", accountKey: null, ownerId: null },
        baseCurrency: "CHF",
      }),
    );
    assert.match(html, /Realisiert: \+100\.00 CHF · Dividenden: \+5\.00 CHF/);
    assert.match(html, /\+200\.00/);
  });

  it("shows MAX gain versus invested capital and ignores deposits in the period KPI", () => {
    const html = render(
      createElement(DepotHistoryPanel, {
        depot: depot({
          range: "MAX",
          points: [
            {
              date: "2024-01-01",
              marketValueChf: "1000",
              investedCapitalChf: "800",
              unrealizedPnlChf: "200",
              returnPct: "25",
            },
            {
              date: "2026-12-21",
              marketValueChf: "12000",
              investedCapitalChf: "10000",
              unrealizedPnlChf: "2000",
              returnPct: "20",
            },
          ],
          summary: {
            marketValueChf: "12000",
            investedCapitalChf: "10000",
            unrealizedPnlChf: "2000",
            returnPct: "20",
          },
        }),
        filters: { range: "MAX", category: "all", accountKey: null, ownerId: null },
        baseCurrency: "CHF",
      }),
    );
    assert.ok(html.includes(de.depot.performanceHintMax));
    assert.match(html, /\+2&#x27;000\.00/);
    assert.match(html, /20\.0%/);
    assert.doesNotMatch(html, /\+11&#x27;000\.00/);
    assert.equal(html.includes(de.depot.performanceHintPeriod), false);
  });

  it("shows sub-period gain without counting deposits as return", () => {
    const html = render(
      createElement(DepotHistoryPanel, {
        depot: depot({
          range: "1Y",
          points: [
            {
              date: "2025-12-21",
              marketValueChf: "1000",
              investedCapitalChf: "800",
              unrealizedPnlChf: "200",
              returnPct: "25",
            },
            {
              date: "2026-12-21",
              marketValueChf: "2200",
              investedCapitalChf: "1800",
              unrealizedPnlChf: "400",
              returnPct: "22.2222",
            },
          ],
          summary: {
            marketValueChf: "2200",
            investedCapitalChf: "1800",
            unrealizedPnlChf: "400",
            returnPct: "22.2222",
          },
        }),
        filters: { range: "1Y", category: "all", accountKey: null, ownerId: null },
        baseCurrency: "CHF",
      }),
    );
    assert.ok(html.includes(de.depot.performanceHintPeriod));
    assert.match(html, /\+200\.00/);
    assert.match(html, /13\.3%/);
    assert.doesNotMatch(html, /\+1&#x27;200\.00/);
  });

  it("shows Pillar 2 annual values in a Pillar 2 account drawer", () => {
    const dashboard = sampleDashboard();
    dashboard.accounts.push({
      key: "pension-cash",
      kind: "cash",
      name: "Sample Pension Account",
      cashBalanceChf: "42000",
      cashUpdatedAt: "2025-12-31T09:00:00Z",
      investedCost: "0",
      marketValue: "0",
      unrealizedPnl: "0",
      realizedPnl: "0",
      dividends: "0",
      interest: "0",
      transactionCount: 0,
      pricesComplete: true,
      cashLines: [{ currency: "CHF", amount: "42000", amountBase: "42000", updatedAt: "2025-12-31T09:00:00Z", missingFx: false }],
      cashTotalBase: "42000",
      ownerId: 1,
      category: "pillar2",
      latestPillar2Year: 2025,
      pillar2Entries: [
        { year: 2025, valueChf: "42000", updatedAt: "2025-12-31T09:00:00Z" },
        { year: 2024, valueChf: "38000", updatedAt: "2024-12-31T09:00:00Z" },
      ],
    });
    const row = groupPillars(dashboard).find((group) => group.id === "pillar2")?.cash[0];
    assert.ok(row);
    const html = render(
      createElement(AccountDrawer, {
        dashboard,
        row,
        members: dashboard.familyMembers,
        totalWealth: wealthTotals(dashboard).totalWealth,
        onSavePillar2Entry: () => undefined,
        onDeletePillar2Entry: () => undefined,
        onClose: () => undefined,
        onOpenPosition: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, /Jahreswerte \(Säule 2\)/);
    assert.match(html, /2024/);
    assert.match(html, /2025/);
    assert.match(html, /42&#x27;000\.00/);
  });

  it("shows stored annual values for a manual Pillar 2 item", () => {
    const dashboard = sampleDashboard();
    dashboard.manuals = [
      {
        id: 1,
        name: "Sample Pension (Pillar 2)",
        category: "pillar2",
        isLiability: false,
        amount: "42000",
        currency: "CHF",
        amountBase: "42000",
        signedBase: "42000",
        ownerId: 1,
        notes: null,
        institution: "Bank Alpha",
        updatedAt: "2025-06-01T09:00:00Z",
        missingFx: false,
      },
    ];
    const row = groupPillars(dashboard).find((group) => group.id === "pillar2")?.investments[0];
    assert.ok(row);
    const html = render(
      createElement(AccountDrawer, {
        dashboard,
        row,
        members: dashboard.familyMembers,
        totalWealth: wealthTotals(dashboard).totalWealth,
        onClose: () => undefined,
        onOpenPosition: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, /Jahreswerte \(Säule 2\)/);
    assert.match(html, /2025/);
    assert.match(html, /42&#x27;000\.00/);
  });
});
