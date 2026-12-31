import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";

import { AccountDrawer } from "./components/AccountDrawer";
import { GearMenu } from "./components/GearMenu";
import { Header } from "./components/Header";
import { ManageHub } from "./components/ManageHub";
import { ManualItemsPanel } from "./components/ManualItemsPanel";
import { PillarDrilldown } from "./components/PillarDrilldown";
import { PositionDetail } from "./components/PositionDetail";
import { PositionsView } from "./components/PositionsView";
import { WealthHome } from "./components/WealthHome";
import { brokerDashboard, sampleMembers } from "./testData";
import { render } from "./testMarkup";
import { de } from "./i18n/de";
import { groupPillars, wealthTotals, type PillarAccountRow } from "./pillars";
import { todayLocalIso } from "./timezone";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type Dashboard } from "./types";

function testDashboard(): Dashboard {
  return brokerDashboard({
    familyMembers: sampleMembers().filter((member) => member.kind === "person"),
    owners: [
      { ownerId: 1, name: "Person A", kind: "person", netWorth: "95.00", sharePct: "67.857143" },
      { ownerId: 2, name: "Person B", kind: "person", netWorth: "45.00", sharePct: "32.142857" },
      { ownerId: 3, name: "Joint", kind: "joint", netWorth: "0.00", sharePct: "0" },
    ],
  });
}

describe("wealth redesign", () => {
  const dashboard = testDashboard();
  const groups = groupPillars(dashboard);
  const totals = wealthTotals(dashboard);

  it("renders a CHF-only header with Wealth, Positions, and owner filters", () => {
    const html = render(
      createElement(Header, {
        view: "wealth",
        members: dashboard.familyMembers,
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.doesNotMatch(html, />CHF</);
    assert.match(html, new RegExp(de.view.wealth));
    assert.match(html, new RegExp(de.view.cashflow));
    assert.match(html, new RegExp(de.view.mortgage));
    assert.match(html, new RegExp(de.view.planning));
    assert.doesNotMatch(html, new RegExp(`>Verlauf<`));
    assert.doesNotMatch(html, new RegExp(`>Positionen<`));
    assert.match(html, /Person A/);
    assert.match(html, /Person B/);
    assert.match(html, new RegExp(de.personFilter.all));
    assert.doesNotMatch(html, />EN</);
    assert.doesNotMatch(html, />DE</);
    assert.doesNotMatch(html, />EUR</);
    assert.doesNotMatch(html, />USD</);
  });

  it("renders the calm wealth home with whole-franc totals and drilldown rows", () => {
    const html = render(
      createElement(WealthHome, {
        dashboard,
        totals,
        wealth: { points: [], gaps: [] },
        monthlyOpen: true,
        monthLabel: "Dezember",
        onOpenBucket: () => undefined,
        onOpenPositions: () => undefined,
        onOpenAnalysis: () => undefined,
        onOpenHistory: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.summary.netWorth));
    assert.match(html, new RegExp(de.wealthHome.freeTitle));
    assert.match(html, new RegExp(de.wealthHome.pillar3aTitle));
    assert.match(html, new RegExp(de.wealthHome.pillar2Title));
    assert.match(html, /Reserven &amp; Konten/);
    assert.match(html, /Immobilien &amp; Schulden/);
    assert.match(html, /Details &amp; Aufschl\u00fcsselung/);
    assert.match(html, new RegExp(de.wealthHome.positionsTitle));
    assert.match(html, /Verlauf &amp; Monats-Update/);
    assert.match(html, /aria-expanded="false"/);
    assert.doesNotMatch(html, /ohne S\u00e4ule 2/);
    assert.match(html, />1M</);
    assert.match(html, />Alles</);
    assert.doesNotMatch(html, new RegExp(de.owners.title));
  });

  it("shows the household person breakdown inside the details accordion", () => {
    const html = render(
      createElement(WealthHome, {
        dashboard,
        totals,
        wealth: { points: [], gaps: [] },
        monthlyOpen: false,
        monthLabel: "Dezember",
        initialDetailsOpen: true,
        onOpenBucket: () => undefined,
        onOpenPositions: () => undefined,
        onOpenAnalysis: () => undefined,
        onOpenHistory: () => undefined,
      }),
    );
    assert.match(html, /aria-expanded="true"/);
    assert.match(html, new RegExp(de.owners.title));
    assert.match(html, /Person A/);
    assert.match(html, /Person B/);
    assert.match(html, /Gemeinsam/);
    assert.match(html, /95\.00/);
    assert.match(html, /45\.00/);
  });

  it("keeps exact rappen and account actions on the pillar drilldown", () => {
    const html = render(
      createElement(PillarDrilldown, {
        dashboard,
        bucket: "pillar3a",
        members: dashboard.familyMembers,
        onBack: () => undefined,
        onOpenAccount: () => undefined,
        onOpenPositions: () => undefined,
        onImport: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.wealthHome.back));
    assert.match(html, new RegExp(de.wealthHome.pillar3aAll));
    assert.match(html, /\d+\.\d{2}/);
    assert.match(html, new RegExp(de.wealthHome.accounts));
  });

  it("renders grouped positions with search and a missing-quote badge", () => {
    const html = render(
      createElement(PositionsView, {
        dashboard,
        detail: null,
        expandedId: null,
        onBack: () => undefined,
        onExpand: () => undefined,
        detailPanel: null,
      }),
    );
    assert.match(html, new RegExp(de.positions.title));
    assert.match(html, new RegExp(de.wealthHome.search));
    assert.match(html, /Aktien &amp; ETFs/);
    assert.match(html, /Sample Equity ETF/);
    assert.match(html, /Sample Bond ETF/);
  });

  it("filters positions to the account opened from a drilldown", () => {
    const html = render(
      createElement(PositionsView, {
        dashboard,
        detail: null,
        expandedId: null,
        accountKey: FREE_ASSETS_ACCOUNT,
        onBack: () => undefined,
        onExpand: () => undefined,
        detailPanel: null,
      }),
    );
    assert.match(html, /Sample Equity ETF/);
    assert.doesNotMatch(html, /Sample Bond ETF/);
    assert.match(html, /Sample Brokerage/);
  });

  it("opens the gear menu with theme, manage, and quote refresh", () => {
    const html = render(
      createElement(GearMenu, {
        lastMarketRefreshAt: "2026-06-10T06:15:00Z",
        pendingRefresh: false,
        quotesLive: true,
        onRefresh: () => undefined,
        onManage: () => undefined,
        defaultOpen: true,
      }),
    );
    assert.match(html, new RegExp(de.header.refresh));
    assert.match(html, new RegExp(de.theme.light));
    assert.match(html, new RegExp(de.theme.dark));
    assert.match(html, /Verwalten/);
    assert.match(html, /Darstellung/);
    // On a small phone the last row must stay in reach.
    assert.match(html, /max-h-\[calc\(100dvh[^"]*overflow-y-auto/);
    assert.doesNotMatch(html, /Sicherheit &amp; Tresor sperren/);
  });

  it("renders the manage hub cards", () => {
    const html = render(
      createElement(ManageHub, {
        members: dashboard.familyMembers,
        accounts: dashboard.accounts,
        manuals: dashboard.manuals,
        aliases: [],
        unpricedCount: 0,
        lastMarketRefreshAt: null,
        preview: true,
        onClose: () => undefined,
        onOpenAccounts: () => undefined,
        onImport: () => undefined,
        onOpenManuals: () => undefined,
        onOpenQuotes: () => undefined,
        onOpenMembers: () => undefined,
        onRefresh: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.manageHub.title));
    assert.match(html, new RegExp(de.manageHub.accounts));
    assert.match(html, new RegExp(de.manageHub.import));
    assert.match(html, /ISIN-Zuordnungen &amp; Live-Kurse/);
    assert.match(html, /Tresor &amp; Sicherheit/);
    assert.match(html, /Person A/);
  });

  it("dates the last price refresh and says today only for today", () => {
    const refreshed = (at: string) => [
      render(
        createElement(GearMenu, {
          lastMarketRefreshAt: at,
          pendingRefresh: false,
          quotesLive: true,
          defaultOpen: true,
        }),
      ),
      render(
        createElement(ManageHub, {
          members: [],
          accounts: [],
          manuals: [],
          aliases: [],
          unpricedCount: 0,
          lastMarketRefreshAt: at,
          preview: false,
          onClose: () => undefined,
          onOpenAccounts: () => undefined,
          onImport: () => undefined,
          onOpenManuals: () => undefined,
          onOpenQuotes: () => undefined,
          onOpenMembers: () => undefined,
          onRefresh: () => undefined,
        }),
      ),
      render(
        createElement(ManualItemsPanel, {
          members: dashboard.familyMembers,
          manuals: [
            {
              id: 1,
              name: "Sample Residence",
              category: "real_estate",
              isLiability: false,
              amount: "1",
              currency: "CHF",
              amountBase: "1",
              signedBase: "1",
              missingFx: false,
              ownerId: 1,
              notes: null,
              institution: null,
              updatedAt: at,
            },
          ],
          pending: false,
          onUpdateManual: () => undefined,
          onCreateManual: () => undefined,
        }),
      ),
    ];
    for (const html of refreshed("2024-06-10T06:15:00Z")) {
      assert.match(html, /10\.06\.2024/);
      assert.doesNotMatch(html, new RegExp(de.common.today));
    }
    for (const html of refreshed(new Date().toISOString())) {
      assert.match(html, new RegExp(de.common.today));
    }
  });

  it("renders the account slide-over", () => {
    const row = groups[0]?.investments[0];
    assert.ok(row);
    const html = renderDrawer(dashboard, row, totals.totalWealth);
    assert.match(html, new RegExp(de.accountDrawer.subtitle));
    assert.match(html, new RegExp(de.accountDrawer.accountTotal));
    assert.match(html, new RegExp(de.accountDrawer.performance));
    assert.match(html, new RegExp(de.accountDrawer.positions));
    assert.match(html, /Sample Equity ETF/);
    assert.match(html, /IE00SYNTH001/);
  });

  it("names an incomplete cost basis in the position rows instead of a performance figure", () => {
    const partial = testDashboard();
    const holding = partial.holdings.find((item) => item.accountKey === FREE_ASSETS_ACCOUNT);
    assert.ok(holding);
    holding.figuresIncomplete = true;
    holding.costBasis = null;
    holding.unrealizedPnl = null;
    const investRow = groupPillars(partial)
      .find((group) => group.id === "free")
      ?.investments.find((item) => item.accountKey === FREE_ASSETS_ACCOUNT);
    assert.ok(investRow);

    const drawer = renderDrawer(partial, investRow, wealthTotals(partial).totalWealth);
    assert.match(drawer, new RegExp(`>${de.holdings.partial}<`));
    assert.ok(drawer.includes(`title="${de.holdings.partialHint}"`));

    const detail = render(
      createElement(PositionDetail, {
        detail: {
          kind: "security",
          name: "Sample Equity ETF",
          instrument: "IE00SYNTH001",
          accountKey: FREE_ASSETS_ACCOUNT,
          accountName: "Sample Brokerage",
          nativeCurrency: "CHF",
          quantity: "2",
          avgCostNative: null,
          avgCostBase: null,
          costBasisNative: null,
          costBasisBase: null,
          price: "27.5",
          priceDate: "2024-06-01",
          priceSource: "yahoo",
          fxRate: "1",
          fxPair: null,
          marketValueNative: "55",
          marketValueBase: "55",
          unrealizedPnl: null,
          unrealizedPnlPct: null,
          realizedPnl: "0",
          dividends: "0",
          portfolioWeightPct: "10",
          missingPrice: false,
          missingFx: false,
          figuresIncomplete: true,
          editable: false,
          ticker: "SAMP",
          listingExchange: "SW",
          listingCurrency: "CHF",
          listingSource: "manual",
          transactions: [],
        },
        baseCurrency: "CHF",
        pendingTicker: false,
        pendingPrice: false,
        onEdit: () => undefined,
        onDelete: () => undefined,
        onSaveTicker: () => undefined,
        onSavePrice: () => undefined,
      }),
    );
    assert.ok(detail.includes(de.holdings.partialHint));
    assert.ok(!detail.includes(de.detail.avgCostNative), "an unknown native cost has no row");
    assert.ok(!detail.includes(de.detail.costNative));
  });

  it("offers to remove a manual price only while one is active", () => {
    const detailFor = (priceSource: string) =>
      render(
        createElement(PositionDetail, {
          detail: {
            kind: "security",
            name: "Sample Equity ETF",
            instrument: "IE00SYNTH001",
            accountKey: FREE_ASSETS_ACCOUNT,
            accountName: "Sample Brokerage",
            nativeCurrency: "CHF",
            quantity: "2",
            avgCostNative: "25",
            avgCostBase: "25",
            costBasisNative: "50",
            costBasisBase: "50",
            price: "27.5",
            priceDate: "2024-06-01",
            priceSource,
            fxRate: "1",
            fxPair: null,
            marketValueNative: "55",
            marketValueBase: "55",
            unrealizedPnl: "5",
            unrealizedPnlPct: "10",
            realizedPnl: "0",
            dividends: "0",
            portfolioWeightPct: "10",
            missingPrice: false,
            missingFx: false,
            figuresIncomplete: false,
            editable: false,
            ticker: "SAMP",
            listingExchange: "SW",
            listingCurrency: "CHF",
            listingSource: "manual",
            transactions: [
              { tradeDate: "2024-01-02", kind: "Buy", quantity: "2", price: "25", fees: null, amount: "50", currency: "CHF" },
              { tradeDate: "2024-03-01", kind: "Sell", quantity: "1", price: "27", fees: null, amount: "27", currency: "CHF" },
            ],
          },
          baseCurrency: "CHF",
          pendingTicker: false,
          pendingPrice: false,
          onEdit: () => undefined,
          onDelete: () => undefined,
          onSaveTicker: () => undefined,
          onSavePrice: () => undefined,
          onClearPrice: () => undefined,
        }),
      );
    const manual = detailFor("manual");
    assert.ok(manual.includes(de.detailPrice.overrideActive));
    assert.match(manual, new RegExp(`>${de.detailPrice.clear}<`));
    assert.ok(manual.includes('value="2024-06-01"'), "editing an override keeps its date");

    assert.match(manual, new RegExp(`>${de.detail.kinds.buy}<`));
    assert.match(manual, new RegExp(`>${de.detail.kinds.sell}<`));
    assert.doesNotMatch(manual, />(Buy|Sell)</);

    const automatic = detailFor("yahoo");
    assert.equal(automatic.includes(de.detailPrice.overrideActive), false);
    assert.equal(automatic.includes(de.detailPrice.clear), false);
    assert.ok(automatic.includes(`value="${todayLocalIso()}"`), "a new manual price is dated today");
  });

  it("says why the totals are empty while a liability has no CHF value", () => {
    assert.equal(renderHome(dashboard).includes(de.summary.liabilityUnvalued), false);
    const withDebt = testDashboard();
    withDebt.manuals.push({
      id: 99,
      name: "Sample Foreign Loan",
      category: "debt",
      isLiability: true,
      amount: "30",
      currency: "GBP",
      ownerId: 1,
      notes: null,
      amountBase: null,
      signedBase: null,
      missingFx: true,
      updatedAt: "2024-06-01T00:00:00Z",
    });
    const html = renderHome(withDebt);
    assert.ok(html.includes(de.summary.liabilityUnvalued));
    assert.ok(html.includes(de.common.notAvailable));
  });

  it("opens a cash-only drawer", () => {
    const scoped = scopedDashboard();
    const scopedGroups = groupPillars(scoped);
    const scopedTotals = wealthTotals(scoped);
    const cashRow = scopedGroups[0]?.cash.find((row) => row.name === "Sample Brokerage");
    const investRow = scopedGroups[0]?.investments.find((row) => row.name === "Sample Brokerage");
    assert.ok(cashRow);
    assert.ok(investRow);
    const drawer = render(
      createElement(AccountDrawer, {
        dashboard: scoped,
        row: cashRow,
        members: scoped.familyMembers,
        totalWealth: scopedTotals.totalWealth,
        onClose: () => undefined,
        onOpenPosition: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(drawer, new RegExp(de.accountDrawer.cashChf));
    assert.match(drawer, new RegExp(de.accountDrawer.cashForeign));
    assert.match(drawer, new RegExp(de.accountDrawer.editCash));
    assert.match(drawer, /40\.00/);
    assert.match(drawer, /75\.0%/);
    assert.match(drawer, /25\.0%/);
    assert.doesNotMatch(drawer, /Sample Equity ETF/);
    assert.doesNotMatch(drawer, /IE00SYNTH001/);
    assert.doesNotMatch(drawer, new RegExp(de.accountDrawer.performance));
    assert.doesNotMatch(drawer, /95\.00/);
    assert.doesNotMatch(drawer, new RegExp(`${de.pillars.investments} ·`));
  });

  it("opens an investments-only drawer", () => {
    const scoped = scopedDashboard();
    const scopedGroups = groupPillars(scoped);
    const scopedTotals = wealthTotals(scoped);
    const cashRow = scopedGroups[0]?.cash.find((row) => row.name === "Sample Brokerage");
    const investRow = scopedGroups[0]?.investments.find((row) => row.name === "Sample Brokerage");
    assert.ok(cashRow);
    assert.ok(investRow);
    const drawer = render(
      createElement(AccountDrawer, {
        dashboard: scoped,
        row: investRow,
        members: scoped.familyMembers,
        totalWealth: scopedTotals.totalWealth,
        onClose: () => undefined,
        onOpenPosition: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(drawer, /Sample Equity ETF/);
    assert.match(drawer, /IE00SYNTH001/);
    assert.match(drawer, new RegExp(de.accountDrawer.performance));
    assert.match(drawer, /55\.00/);
    assert.match(drawer, /100\.0%/);
    assert.doesNotMatch(drawer, new RegExp(de.accountDrawer.cashChf));
    assert.doesNotMatch(drawer, new RegExp(de.accountDrawer.cashForeign));
    assert.doesNotMatch(drawer, new RegExp(de.accountDrawer.editCash));
    assert.doesNotMatch(drawer, /95\.00/);
    assert.doesNotMatch(drawer, new RegExp(`${de.pillars.cash} ·`));
  });

  it("takes no yearly value for a depot and lets an older one be deleted", () => {
    const dashboard = testDashboard();
    const depot = dashboard.accounts[0]!;
    depot.category = "pillar2";
    const open = (canEdit = true) => {
      const row = groupPillars(dashboard).flatMap((group) => group.investments).find((item) => item.accountKey === depot.key);
      assert.ok(row);
      return render(
        createElement(AccountDrawer, {
          dashboard,
          row,
          members: dashboard.familyMembers,
          totalWealth: null,
          onSavePillar2Entry: canEdit ? () => undefined : undefined,
          onDeletePillar2Entry: canEdit ? () => undefined : undefined,
          onClose: () => undefined,
          onOpenPosition: () => undefined,
        }),
      );
    };
    assert.ok(!open().includes(de.hub.pillar2Value));

    depot.pillar2Entries = [{ year: 2023, valueChf: "80000", updatedAt: "2023-12-31T00:00:00Z" }];
    const drawer = open();
    assert.ok(!drawer.includes(de.hub.pillar2Value));
    assert.ok(drawer.includes(`${de.accountDrawer.pillar2DepotHint} ${de.accountDrawer.pillar2DepotDelete}`));
    assert.ok(drawer.includes(de.hub.pillar2Delete.replace("{year}", "2023")));

    // A viewer has no button for it, so nobody asks them to delete it.
    const readOnly = open(false);
    assert.ok(readOnly.includes(de.accountDrawer.pillar2DepotHint));
    assert.ok(!readOnly.includes(de.accountDrawer.pillar2DepotDelete));
    assert.ok(!readOnly.includes(de.hub.pillar2Delete.replace("{year}", "2023")));
  });

  it("keeps Free Assets, Pillar 3a, crypto, and cash drawers isolated", () => {
    const isolated = isolationDashboard();
    const isolatedGroups = groupPillars(isolated);
    const isolatedTotals = wealthTotals(isolated);
    const free = isolatedGroups.find((group) => group.id === "free");
    const pillar3a = isolatedGroups.find((group) => group.id === "pillar3a");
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

    const freeInvestDrawer = renderDrawer(isolated, freeInvest, isolatedTotals.totalWealth);
    assert.match(freeInvestDrawer, /Sample Equity ETF/);
    assert.match(freeInvestDrawer, /55\.00/);
    assert.match(freeInvestDrawer, /100\.0%/);
    assert.doesNotMatch(freeInvestDrawer, /Sample Bond ETF/);
    assert.doesNotMatch(freeInvestDrawer, /Sample World ETF/);
    assert.doesNotMatch(freeInvestDrawer, /Bitcoin/);
    assert.doesNotMatch(freeInvestDrawer, new RegExp(de.accountDrawer.cashChf));
    assert.doesNotMatch(freeInvestDrawer, new RegExp(de.accountDrawer.cashForeign));

    const depotDrawer = renderDrawer(isolated, depotInvest, isolatedTotals.totalWealth);
    assert.match(depotDrawer, /Sample World ETF/);
    assert.match(depotDrawer, /33\.00/);
    assert.doesNotMatch(depotDrawer, /Sample Equity ETF/);
    assert.doesNotMatch(depotDrawer, /Sample Bond ETF/);
    assert.doesNotMatch(depotDrawer, /Bitcoin/);
    assert.doesNotMatch(depotDrawer, new RegExp(de.accountDrawer.cashChf));

    const pillarInvestDrawer = renderDrawer(isolated, pillarInvest, isolatedTotals.totalWealth);
    assert.match(pillarInvestDrawer, /Sample Bond ETF/);
    assert.match(pillarInvestDrawer, /25\.00/);
    assert.match(pillarInvestDrawer, /100\.0%/);
    assert.doesNotMatch(pillarInvestDrawer, /Sample Equity ETF/);
    assert.doesNotMatch(pillarInvestDrawer, /Sample World ETF/);
    assert.doesNotMatch(pillarInvestDrawer, /Bitcoin/);
    assert.doesNotMatch(pillarInvestDrawer, new RegExp(de.accountDrawer.cashChf));

    const cryptoDrawer = renderDrawer(isolated, cryptoRow, isolatedTotals.totalWealth);
    assert.match(cryptoDrawer, /Bitcoin/);
    assert.match(cryptoDrawer, /12\.00/);
    assert.match(cryptoDrawer, /100\.0%/);
    assert.doesNotMatch(cryptoDrawer, /Sample Equity ETF/);
    assert.doesNotMatch(cryptoDrawer, /Sample Bond ETF/);
    assert.doesNotMatch(cryptoDrawer, /Sample World ETF/);
    assert.doesNotMatch(cryptoDrawer, new RegExp(de.accountDrawer.cashChf));
    assert.doesNotMatch(cryptoDrawer, new RegExp(de.accountDrawer.cashForeign));

    const freeCashDrawer = renderDrawer(isolated, freeCash, isolatedTotals.totalWealth);
    assert.match(freeCashDrawer, new RegExp(de.accountDrawer.cashChf));
    assert.match(freeCashDrawer, /40\.00/);
    assert.doesNotMatch(freeCashDrawer, /Sample Equity ETF/);
    assert.doesNotMatch(freeCashDrawer, /Sample Bond ETF/);
    assert.doesNotMatch(freeCashDrawer, /Sample World ETF/);
    assert.doesNotMatch(freeCashDrawer, /Bitcoin/);
    assert.doesNotMatch(freeCashDrawer, /20\.00/);

    const pillarCashDrawer = renderDrawer(isolated, pillarCash, isolatedTotals.totalWealth);
    assert.match(pillarCashDrawer, new RegExp(de.accountDrawer.cashChf));
    assert.match(pillarCashDrawer, /20\.00/);
    assert.doesNotMatch(pillarCashDrawer, /Sample Equity ETF/);
    assert.doesNotMatch(pillarCashDrawer, /Sample Bond ETF/);
    assert.doesNotMatch(pillarCashDrawer, /Bitcoin/);
    assert.doesNotMatch(pillarCashDrawer, /40\.00/);
  });
});

function scopedDashboard(): Dashboard {
  const dashboard = testDashboard();
  const brokerage = dashboard.accounts[0];
  assert.ok(brokerage);
  brokerage.cashBalanceChf = "30";
  brokerage.cashTotalBase = "40";
  brokerage.cashLines = [
    { currency: "CHF", amount: "30", amountBase: "30", updatedAt: "2024-06-01T00:00:00Z", missingFx: false },
    { currency: "USD", amount: "10", amountBase: "10", updatedAt: "2024-06-01T00:00:00Z", missingFx: false },
  ];
  return dashboard;
}

function isolationDashboard(): Dashboard {
  const dashboard = testDashboard();
  const free = dashboard.accounts[0];
  const pillar = dashboard.accounts[1];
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
  dashboard.holdings[1]!.ownerId = 1;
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
  dashboard.accounts.push({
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
    institution: "Broker Beta",
    category: "free_assets",
  });
  dashboard.crypto = [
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
  ];
  return dashboard;
}

function renderHome(dashboard: Dashboard): string {
  return render(
    createElement(WealthHome, {
      dashboard,
      totals: wealthTotals(dashboard),
      wealth: { points: [], gaps: [] },
      monthlyOpen: true,
      monthLabel: "Dezember",
      onOpenBucket: () => undefined,
      onOpenPositions: () => undefined,
      onOpenAnalysis: () => undefined,
      onOpenHistory: () => undefined,
    }),
  );
}

function renderDrawer(
  dashboard: Dashboard,
  row: PillarAccountRow,
  totalWealth: string | null,
): string {
  return render(
    createElement(AccountDrawer, {
      dashboard,
      row,
      members: dashboard.familyMembers,
      totalWealth,
      onClose: () => undefined,
      onOpenPosition: () => undefined,
      onManage: () => undefined,
    }),
  );
}

