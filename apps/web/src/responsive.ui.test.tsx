import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { AccountDrawer } from "./components/AccountDrawer";
import { BottomNav } from "./components/BottomNav";
import { Drawer } from "./components/Drawer";
import { Header } from "./components/Header";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { groupPillars, wealthTotals } from "./pillars";
import { ThemeProvider } from "./theme";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type Dashboard } from "./types";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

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
    ],
    holdings: [
      {
        accountKey: FREE_ASSETS_ACCOUNT,
        isin: "IE00SYNTH001",
        securityName: "Sample Equity ETF",
        shares: "5",
        costBasisChf: "50",
        costBasis: "50",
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
        marketValue: "55",
        unrealizedPnl: "5",
        missingPrice: false,
        missingFx: false,
        ownerId: 1,
      },
    ],
    crypto: [],
    manuals: [],
    familyMembers: [
      { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
      { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
    ],
    owners: [
      { ownerId: 1, name: "Person A", kind: "person", netWorth: "80", sharePct: "57.1" },
      { ownerId: 2, name: "Person B", kind: "person", netWorth: "40", sharePct: "28.6" },
      { ownerId: 3, name: "Joint", kind: "joint", netWorth: "20", sharePct: "14.3" },
    ],
    unpricedOpenCount: 0,
    hasTransactions: true,
  };
}

describe("responsive and theme chrome", () => {
  it("keeps the desktop tabs in the header and a compact theme toggle", () => {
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
    assert.match(html, /hidden rounded-full bg-sand p-1 md:flex/);
    assert.match(html, new RegExp(de.header.profile));
    assert.doesNotMatch(html, />CHF</);
    assert.doesNotMatch(html, />EN</);
    assert.doesNotMatch(html, />EUR</);
  });

  it("renders a mobile bottom bar for the four primary views", () => {
    const html = render(createElement(BottomNav, { view: "wealth", onView: () => undefined }));
    assert.match(html, /md:hidden/);
    assert.match(html, /safe-area-inset-bottom/);
    assert.match(html, /safe-area-inset-left/);
    assert.match(html, /safe-area-inset-right/);
    assert.match(html, /grid-cols-4/);
    assert.match(html, new RegExp(de.view.wealth));
    assert.match(html, new RegExp(de.view.cashflow));
    assert.match(html, new RegExp(de.view.mortgage));
    assert.match(html, new RegExp(de.view.planning));
    assert.doesNotMatch(html, new RegExp("Positionen"));
    assert.doesNotMatch(html, new RegExp("Verlauf"));
    assert.match(html, /aria-current="page"/);
    assert.match(html, /<svg /);
  });

  it("opens drawers as side overlay sheets with safe-area padding", () => {
    const html = render(
      createElement(Drawer, {
        title: "Sample drawer",
        open: true,
        onClose: () => undefined,
        children: createElement("p", null, "Body"),
      }),
    );
    assert.match(html, /justify-end/);
    assert.match(html, /h-\[100dvh\]/);
    assert.match(html, /overflow-y-auto/);
    assert.match(html, /safe-area-inset-top/);
    assert.match(html, /safe-area-inset-bottom/);
    assert.match(html, /safe-area-inset-left/);
    assert.match(html, /safe-area-inset-right/);
    assert.match(html, /min-h-11/);
    assert.match(html, /min-w-11/);
    assert.match(html, /drawer-sheet/);
    assert.doesNotMatch(html, /items-end/);
    assert.doesNotMatch(html, /rounded-t-\[22px\]/);
  });

  it("keeps the iPhone viewport covering the display cutout", () => {
    const html = readFileSync(join(import.meta.dirname, "..", "index.html"), "utf8");
    assert.match(html, /viewport-fit=cover/);
  });

  it("keeps the header clear of the top safe area", () => {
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
    assert.match(html, /safe-area-inset-top/);
  });

  it("keeps compact account tap targets in a full-height drawer", () => {
    const dashboard = sampleDashboard();
    const totals = wealthTotals(dashboard);
    const groups = groupPillars(dashboard);
    const html = render(
      createElement(AccountDrawer, {
        dashboard,
        row: groups[0]!.investments[0]!,
        members: dashboard.familyMembers,
        totalWealth: totals.totalWealth,
        onClose: () => undefined,
        onOpenPosition: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, /min-h-11/);
    assert.match(html, /min-w-11/);
    assert.match(html, /h-\[100dvh\]/);
  });
});
