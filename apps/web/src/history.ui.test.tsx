import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { Header } from "./components/Header";
import { HistoryView } from "./components/HistoryView";
import { subtractDecimal } from "./decimal";
import {
  chartCeiling,
  chartFloor,
  filterHistoryRange,
  hasOtherLayer,
  rangeDelta,
  pillarBreakdown,
  pillarStackTop,
  scrubIndex,
  type ChartGeometry,
} from "./historyChart";
import { I18nProvider } from "./i18n";
import { ThemeProvider } from "./theme";
import { de } from "./i18n/de";
import { wealthTotals } from "./pillars";
import { dateInTimezone, formatZurichClock, timezoneAbbreviation, todayLocalIso } from "./timezone";
import { FREE_ASSETS_ACCOUNT, PILLAR_3A_ACCOUNT, type Dashboard, type NetWorthSnapshot } from "./types";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

/** The same points as stored snapshots and as the daily wealth of the chart. */
function daily(points: NetWorthSnapshot[]) {
  return { points, wealth: { points, gaps: [] } };
}

/** A snapshot whose three pillars add up to the total: 100 in pillar 3a, 50 in pillar 2. */
function point(date: string, total: string, monthly = false): NetWorthSnapshot {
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
    freeAssets: subtractDecimal(total, "150"),
    pillar3a: "100",
    pillar2: "50",
    isMonthlyCheckin: monthly,
    checkinNote: monthly ? "Month close" : null,
    source: monthly ? "import" : "auto",
  };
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
        cashLines: [],
        cashTotalBase: "40",
        ownerId: 1,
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
        cashLines: [],
        cashTotalBase: "20",
        ownerId: 2,
        category: "pillar3a",
      },
    ],
    holdings: [],
    crypto: [],
    manuals: [],
    familyMembers: [
      { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
      { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
    ],
    owners: [],
    unpricedOpenCount: 0,
    hasTransactions: true,
  };
}

describe("history view", () => {
  const dashboard = sampleDashboard();
  const totals = wealthTotals(dashboard);
  const status = {
    autoSnapshotEnabled: true,
    scheduleTime: "22:30",
    scheduleTimezone: "Europe/Zurich",
    lastSnapshotDate: "2024-06-01",
    lastSnapshotAt: "2024-06-01T22:30:00Z",
  };

  it("keeps Wealth and Cashflow as the two header views", () => {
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
    assert.match(html, new RegExp(de.view.wealth));
    assert.match(html, new RegExp(de.view.cashflow));
    assert.doesNotMatch(html, new RegExp(`>Verlauf<`));
    assert.doesNotMatch(html, new RegExp(`>Positionen<`));
    assert.match(html, /Person A/);
  });

  it("renders a multi-point wealth chart with monthly markers", () => {
    const html = render(
      createElement(HistoryView, {
        ...daily([
          point("2024-01-31", "700", true),
          point("2024-03-31", "740", true),
          point("2024-06-01", "800"),
        ]),
        totals,
        status,
        baseCurrency: "CHF",
        pendingMark: false,
        pendingImport: false,
        onImport: () => undefined,
        onMarkMonthly: () => undefined,
      }),
    );
    assert.match(html, new RegExp(de.timeline.title));
    assert.match(html, /T\u00e4gliche automatische St\u00e4nde/);
    assert.match(html, new RegExp(de.timeline.modePillars));
    assert.match(html, /Total &amp; ohne Vorsorge/);
    assert.match(html, new RegExp(de.wealthHome.pastUpdates));
    assert.match(html, new RegExp(de.timeline.howTitle));
    assert.match(html, new RegExp(de.timeline.importHistory.replace(/[()]/g, "\\$&")));
    assert.match(html, new RegExp(de.timeline.markMonthly));
    assert.match(html, /Automatischer Stand aktiv/);
    assert.match(html, /<svg/);
  });

  it("renders the single-point empty chart state", () => {
    const html = render(
      createElement(HistoryView, {
        ...daily([point("2024-06-01", "800")]),
        totals,
        status,
        baseCurrency: "CHF",
        pendingMark: false,
        pendingImport: false,
        onImport: () => undefined,
        onMarkMonthly: () => undefined,
      }),
    );
    assert.match(html, /Ein Stand ist gespeichert/);
    assert.match(html, new RegExp(de.timeline.autoActive));
    assert.match(html, new RegExp(de.timeline.importHistory.replace(/[()]/g, "\\$&")));
    assert.doesNotMatch(html, /<svg/);
  });

  it("filters ranges and switches chart modes", () => {
    const points = [
      point("2023-01-31", "500", true),
      point("2024-05-01", "760"),
      point("2024-06-01", "800", true),
    ];
    assert.equal(filterHistoryRange(points, "all").length, 3);
    assert.equal(filterHistoryRange(points, "1m").length, 2);
    const monthEnd = [
      point("2025-01-31", "20000", true),
      point("2025-02-28", "20400", true),
      point("2025-03-31", "20800", true),
    ];
    assert.equal(filterHistoryRange(monthEnd, "1m").length, 2);
    assert.equal(chartCeiling(monthEnd, "pillars"), 20800);
    assert.equal(chartCeiling(monthEnd, "total"), 20800);
    assert.equal(chartFloor(monthEnd, "pillars"), 0);
    const pillars = render(
      createElement(HistoryView, {
        points,
        wealth: { points, gaps: [] },
        totals,
        status,
        baseCurrency: "CHF",
        pendingMark: false,
        pendingImport: false,
        initialRange: "all",
        initialMode: "pillars",
        onImport: () => undefined,
        onMarkMonthly: () => undefined,
      }),
    );
    const totalsMode = render(
      createElement(HistoryView, {
        points,
        wealth: { points, gaps: [] },
        totals,
        status,
        baseCurrency: "CHF",
        pendingMark: false,
        pendingImport: false,
        initialRange: "1m",
        initialMode: "total",
        onImport: () => undefined,
        onMarkMonthly: () => undefined,
      }),
    );
    assert.match(pillars, new RegExp(`aria-pressed="true"[^>]*>${de.history.rangeAll}<`));
    assert.match(pillars, new RegExp(`aria-pressed="true"[^>]*>${de.timeline.modePillars}<`));
    assert.match(totalsMode, /aria-pressed="true"[^>]*>1M</);
    assert.match(totalsMode, /aria-pressed="true"[^>]*>Total &amp; ohne Vorsorge</);
  });
});

describe("history range math", () => {
  it("does not divide by a zero start written as 0.00", () => {
    const change = rangeDelta([point("2024-05-01", "0.00"), point("2024-06-01", "800")]);
    assert.deepEqual(change, { amount: "800", percent: "0", from: "2024-05-01" });
  });
});

describe("pillar chart layers", () => {
  function stackTotal(snapshot: NetWorthSnapshot): number {
    return pillarStackTop(snapshot) + Number(pillarBreakdown(snapshot).other);
  }

  it("adds net property and other assets as a fourth layer that reaches the total", () => {
    const withProperty: NetWorthSnapshot = {
      ...point("2024-06-01", "900"),
      freeAssets: "500",
      manualAssets: "350",
      liabilities: "50",
    };
    assert.deepEqual(pillarBreakdown(withProperty), {
      free: "500",
      pillar3a: "100",
      pillar2: "50",
      other: "250",
    });
    assert.equal(pillarStackTop(withProperty), 650);
    assert.equal(stackTotal(withProperty), 900);
    assert.equal(chartCeiling([withProperty], "pillars"), 900);
    assert.equal(hasOtherLayer([withProperty]), true);
    assert.equal(hasOtherLayer([point("2024-06-01", "900")]), false);
  });

  it("shows net debt as a negative layer and keeps the scale on the pillars", () => {
    const withDebt: NetWorthSnapshot = {
      ...point("2024-06-01", "500"),
      freeAssets: "500",
      liabilities: "150",
    };
    assert.equal(pillarBreakdown(withDebt).other, "-150");
    assert.equal(stackTotal(withDebt), 500);
    assert.equal(chartCeiling([withDebt], "pillars"), 650);
    assert.equal(chartFloor([withDebt], "pillars"), 0);

    const underwater: NetWorthSnapshot = { ...withDebt, totalNetWorth: "-200", liabilities: "850" };
    assert.equal(pillarBreakdown(underwater).other, "-850");
    assert.equal(chartFloor([underwater], "pillars"), -200);
    assert.equal(chartFloor([underwater], "total"), -350);
  });

  it("derives the free layer of a legacy row instead of counting the total twice", () => {
    const legacyWithPensions: NetWorthSnapshot = {
      ...point("2024-01-31", "800"),
      freeAssets: null,
    };
    assert.deepEqual(pillarBreakdown(legacyWithPensions), {
      free: "650",
      pillar3a: "100",
      pillar2: "50",
      other: "0",
    });
    assert.equal(stackTotal(legacyWithPensions), 800);
    assert.equal(chartCeiling([legacyWithPensions], "pillars"), 800);

    const legacyTotalOnly: NetWorthSnapshot = {
      ...point("2024-01-31", "800"),
      freeAssets: undefined,
      pillar3a: null,
      pillar2: undefined,
    };
    assert.deepEqual(pillarBreakdown(legacyTotalOnly), {
      free: "800",
      pillar3a: "0",
      pillar2: "0",
      other: "0",
    });
  });

  it("lists the fourth layer in the legend only when a visible snapshot has one", () => {
    const base = {
      totals: wealthTotals(sampleDashboard()),
      status: null,
      baseCurrency: "CHF",
      pendingMark: false,
      pendingImport: false,
      initialRange: "all" as const,
      onImport: () => undefined,
      onMarkMonthly: () => undefined,
    };
    const plain = render(
      createElement(HistoryView, {
        ...base,
        ...daily([point("2024-05-01", "760"), point("2024-06-01", "800")]),
      }),
    );
    const otherLabel = de.timeline.tooltipOther.replace("&", "&amp;");
    assert.equal(plain.includes(otherLabel), false);

    const withProperty = render(
      createElement(HistoryView, {
        ...base,
        ...daily([
          point("2024-05-01", "760"),
          { ...point("2024-06-01", "900"), freeAssets: "500" },
        ]),
      }),
    );
    assert.equal(withProperty.includes(otherLabel), true);
    assert.match(withProperty, /var\(--color-prop\)/);
  });
});

describe("time zone display", () => {
  const winter = new Date("2024-01-15T12:00:00Z");
  const summer = new Date("2024-07-15T12:00:00Z");

  it("names Zurich time by season instead of a fixed label", () => {
    assert.equal(timezoneAbbreviation("de", "Europe/Zurich", winter), "MEZ");
    assert.equal(timezoneAbbreviation("de", "Europe/Zurich", summer), "MESZ");
  });

  it("falls back to Zurich when the server reports no zone", () => {
    assert.equal(timezoneAbbreviation("de", null, winter), "MEZ");
    assert.equal(timezoneAbbreviation("de", undefined, summer), "MESZ");
    assert.equal(timezoneAbbreviation("de", "  ", summer), "MESZ");
  });

  it("labels other zones and keeps an unknown name as written", () => {
    assert.equal(timezoneAbbreviation("de", "UTC", summer), "UTC");
    assert.equal(timezoneAbbreviation("de", "America/New_York", summer), "GMT-4");
    assert.equal(timezoneAbbreviation("de", "Mars/Olympus", summer), "Mars/Olympus");
  });

  it("uses the English abbreviation in the English interface", () => {
    assert.equal(timezoneAbbreviation("en", "UTC", summer), "UTC");
    assert.doesNotMatch(timezoneAbbreviation("en", "Europe/Zurich", winter), /MEZ/);
  });

  it("formats the refresh clock in Europe/Zurich", () => {
    assert.equal(formatZurichClock("2026-06-10T06:15:00Z"), "08:15");
    assert.equal(formatZurichClock("2026-12-10T07:15:00Z"), "08:15");
  });

  it("reads the calendar date of the zone, not of UTC", () => {
    const lateEvening = new Date("2024-01-14T23:30:00Z");
    assert.equal(dateInTimezone("UTC", lateEvening), "2024-01-14");
    assert.equal(dateInTimezone("Europe/Zurich", lateEvening), "2024-01-15");
    assert.equal(dateInTimezone("Europe/Zurich", new Date("2024-07-14T21:59:00Z")), "2024-07-14");
    assert.equal(dateInTimezone("Europe/Zurich", new Date("2024-07-14T22:00:00Z")), "2024-07-15");
    assert.equal(dateInTimezone("America/New_York", new Date("2024-01-15T02:00:00Z")), "2024-01-14");
  });

  it("shows the season's zone name in the schedule status", () => {
    const html = render(
      createElement(HistoryView, {
        ...daily([point("2024-05-01", "760"), point("2024-06-01", "800")]),
        totals: wealthTotals(sampleDashboard()),
        status: {
          autoSnapshotEnabled: true,
          scheduleTime: "22:30",
          scheduleTimezone: "Europe/Zurich",
          lastSnapshotDate: "2024-06-01",
          lastSnapshotAt: "2024-06-01T20:30:00Z",
        },
        baseCurrency: "CHF",
        pendingMark: false,
        pendingImport: false,
        onImport: () => undefined,
        onMarkMonthly: () => undefined,
      }),
    );
    assert.match(html, /22:30 (MEZ|MESZ)/);
    assert.doesNotMatch(html, /22:30 CET/);
  });

  it("uses the device clock without a zone or with an unknown one", () => {
    const at = new Date("2024-03-10T12:00:00Z");
    assert.match(todayLocalIso(at), /^2024-03-(09|10|11)$/);
    assert.equal(dateInTimezone("Mars/Olympus", at), todayLocalIso(at));
    assert.equal(dateInTimezone(null, at), todayLocalIso(at));
  });
});

describe("chart scrubbing", () => {
  const view: ChartGeometry = { viewWidth: 760, viewHeight: 280, padX: 78 };

  it("follows a finger on a narrow phone chart despite the axis padding", () => {
    // History chart inside a 466 px wide viewport: 410 px of width, 224 px of height.
    const bounds = { left: 28, width: 410, height: 224 };
    const scale = Math.min(410 / 760, 224 / 280);
    const xOf = (index: number, count: number) => 28 + (78 + (index / (count - 1)) * (760 - 156)) * scale;
    const count = 30;
    for (const index of [0, 1, 7, 15, 28, 29]) {
      assert.equal(scrubIndex(xOf(index, count), bounds, count, view), index, `point ${index}`);
    }
    const unpadded = Math.round(((xOf(0, count) - bounds.left) / bounds.width) * (count - 1));
    assert.notEqual(unpadded, 0, "ignoring the padding would select a later point than the one touched");
  });

  it("accounts for the centered drawing on a wide chart", () => {
    const bounds = { left: 0, width: 1000, height: 288 };
    const scale = Math.min(1000 / 760, 288 / 280);
    const letterbox = (1000 - 760 * scale) / 2;
    const xOf = (index: number, count: number) => letterbox + (78 + (index / (count - 1)) * (760 - 156)) * scale;
    assert.equal(scrubIndex(xOf(0, 20), bounds, 20, view), 0);
    assert.equal(scrubIndex(xOf(13, 20), bounds, 20, view), 13);
    assert.equal(scrubIndex(xOf(19, 20), bounds, 20, view), 19);
  });

  it("stays on the only point and survives an unmeasured element", () => {
    assert.equal(scrubIndex(200, { left: 0, width: 400, height: 200 }, 1, view), 0);
    assert.equal(scrubIndex(200, { left: 0, width: 400, height: 200 }, 0, view), 0);
    assert.equal(scrubIndex(200, { left: 0, width: 0, height: 0 }, 12, view), 0);
  });

  it("lets the chart take horizontal touch drags and leaves vertical scrolling alone", () => {
    const points = [point("2024-04-01", "700"), point("2024-05-01", "760"), point("2024-06-01", "800")];
    const historyView = render(
      createElement(HistoryView, {
        points,
        wealth: { points, gaps: [] },
        totals: wealthTotals(sampleDashboard()),
        status: null,
        baseCurrency: "CHF",
        pendingMark: false,
        pendingImport: false,
        initialRange: "all",
        onImport: () => undefined,
        onMarkMonthly: () => undefined,
      }),
    );
    assert.match(historyView, /<svg[^>]*style="touch-action:pan-y"/);
  });
});
