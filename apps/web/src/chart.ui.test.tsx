import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";

import { bandPath, chartScale, scrubIndex, timePositions, timeTicks } from "./chart";
import { DepotHistoryPanel } from "./components/DepotHistoryPanel";
import { HistoryView } from "./components/HistoryView";
import { ProjectionBoard } from "./components/ProjectionBoard";
import { WealthHome } from "./components/WealthHome";
import { I18nProvider } from "./i18n";
import { formatAxisDate } from "./i18n/format";
import { de } from "./i18n/de";
import { installTestDom } from "./installTestDom";
import { wealthTotals } from "./pillars";
import { createPreviewClient } from "./preview";
import { ThemeProvider } from "./theme";
import type { DepotHistory, WealthPoint } from "./types";

describe("chart scale", () => {
  it("leaves air around the values and never starts below zero without need", () => {
    const scale = chartScale([1000, 1100]);
    assert.deepEqual(scale, { min: 992, max: 1108, span: 116 });
    assert.equal(chartScale([0, 10]).min, 0);
    assert.ok(chartScale([-200, 100]).min < -200);
  });

  it("starts at zero for stacked layers and survives a flat or an empty line", () => {
    assert.equal(chartScale([1000, 1100], true).min, 0);
    assert.ok(chartScale([500, 500]).span > 0);
    assert.ok(chartScale([]).span > 0);
  });

  it("places points by date, not by their position in the list", () => {
    assert.deepEqual(timePositions(["2024-01-01", "2024-01-02", "2024-01-11"]), [0, 0.1, 1]);
    assert.deepEqual(timePositions(["2024-01-01"]), [0]);
  });

  it("spreads the ticks over the period and never repeats a day", () => {
    const year = timeTicks(["2024-01-01", "2024-12-31"], 3);
    assert.deepEqual(year.map((tick) => tick.date), ["2024-01-01", "2024-07-02", "2024-12-31"]);
    assert.equal(timeTicks(["2024-01-01", "2024-01-02"], 5).length, 2);
    assert.deepEqual(timeTicks([], 5), []);
  });

  it("closes a layer between its two edges", () => {
    const same = (value: number) => value;
    assert.equal(bandPath([0, 0], [2, 3], same, same), "M0.0 2.0 L1.0 3.0 L1.0 0.0 L0.0 0.0 Z");
  });

  it("names the axis dates in the language of the interface", () => {
    assert.equal(formatAxisDate("de", "2025-12-30", "2024-12-30", "2025-12-30"), "Dez 25");
    assert.equal(formatAxisDate("en", "2025-12-30", "2024-12-30", "2025-12-30"), "Dec 25");
    assert.equal(formatAxisDate("de", "2025-12-05", "2025-12-01", "2025-12-30"), "05.12.");
    assert.equal(formatAxisDate("en", "2025-12-05", "2025-12-01", "2025-12-30"), "5 Dec");
  });
});

describe("chart scrubbing", () => {
  const plot = { width: 760, left: 78, right: 28 };
  const positions = [0, 0.1, 0.5, 1];

  it("selects the nearest point despite the space for the axis", () => {
    const xOf = (position: number) => 28 + ((78 + position * (760 - 106)) / 760) * 410;
    const bounds = { left: 28, width: 410 };
    positions.forEach((position, index) => {
      assert.equal(scrubIndex(xOf(position), bounds, positions, plot), index);
    });
    assert.equal(scrubIndex(xOf(0.29), bounds, positions, plot), 1);
    assert.equal(scrubIndex(xOf(0.31), bounds, positions, plot), 2);
    assert.equal(scrubIndex(0, bounds, positions, plot), 0);
    assert.equal(scrubIndex(9999, bounds, positions, plot), 3);
  });

  it("stays on the only point and survives an unmeasured element", () => {
    assert.equal(scrubIndex(200, { left: 0, width: 400 }, [0], plot), 0);
    assert.equal(scrubIndex(200, { left: 0, width: 400 }, [], plot), 0);
    assert.equal(scrubIndex(200, { left: 0, width: 0 }, positions, plot), 0);
  });
});

describe("every chart", () => {
  const point = (snapshotDate: string, totalNetWorth: string): WealthPoint => ({
    snapshotDate,
    totalNetWorth,
    freeAssets: totalNetWorth,
    pillar3a: "0",
    pillar2: "0",
    complete: true,
  });
  const points = [point("2024-04-01", "701"), point("2024-05-01", "762"), point("2024-06-01", "803")];
  const none = () => undefined;

  it("looks the same and shows the values under the pointer", async () => {
    const client = createPreviewClient();
    const dashboard = await client.loadDashboard(null);
    const totals = wealthTotals(dashboard);
    const wealth = { points, gaps: [] };
    const history = (initialMode: "pillars" | "total") =>
      createElement(HistoryView, {
        points: [],
        wealth,
        totals,
        status: null,
        baseCurrency: "CHF",
        pendingMark: false,
        pendingImport: false,
        initialRange: "all",
        initialMode,
        onImport: none,
        onMarkMonthly: none,
      });
    const depot: DepotHistory = {
      range: "MAX",
      asOf: "2024-06-01",
      points: points.map((item) => ({
        date: item.snapshotDate,
        marketValueChf: item.totalNetWorth,
        investedCapitalChf: "600",
        unrealizedPnlChf: "1",
        returnPct: "1",
      })),
      summary: {
        marketValueChf: "803",
        investedCapitalChf: "600",
        unrealizedPnlChf: "1",
        returnPct: "1",
        realizedGainChf: "0",
        dividendsChf: "0",
      },
      coverage: { historicalFetched: true, marketSeriesCount: 1, fallbackCount: 0, fallbackPositions: [] },
      accounts: [],
    } as unknown as DepotHistory;
    const charts: [string, ReturnType<typeof createElement>, RegExp, RegExp][] = [
      [
        "overview",
        createElement(WealthHome, {
          dashboard,
          totals,
          wealth,
          monthlyOpen: false,
          monthLabel: "Juni",
          onOpenBucket: none,
          onOpenPositions: none,
          onOpenAnalysis: none,
          onOpenHistory: none,
        }),
        /01\.04\.2024.*701/,
        /01\.06\.2024.*803/,
      ],
      ["history by pillar", history("pillars"), /01\.04\.2024.*701/, /01\.06\.2024.*803/],
      ["history in total", history("total"), /01\.04\.2024.*701/, /01\.06\.2024.*803/],
      [
        "depot",
        createElement(DepotHistoryPanel, { depot, filters: { range: "MAX" }, baseCurrency: "CHF" }),
        /01\.04\.2024.*701/,
        /01\.06\.2024.*803/,
      ],
      [
        "projection",
        createElement(ProjectionBoard, { dashboard, cashflow: null }),
        new RegExp(de.projection.today),
        /\+5 J/,
      ],
    ];
    for (const [name, node, first, last] of charts) {
      installTestDom();
      const host = document.createElement("div");
      document.body.appendChild(host);
      const root = createRoot(host);
      await act(async () =>
        root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node))),
      );
      const svg = host.querySelector<SVGSVGElement>("svg[data-chart-min]");
      assert.ok(svg, name);
      assert.equal(host.querySelectorAll("svg[data-chart-min]").length, 1, name);
      assert.equal(svg.querySelectorAll("line").length, 3, `${name}: grid`);
      assert.match(svg.outerHTML, /stroke="var\(--color-pine\)" stroke-width="2\.2"/, name);
      assert.equal(svg.style.touchAction, "pan-y", name);
      svg.getBoundingClientRect = () => ({ left: 0, top: 0, width: 760, height: 280 }) as DOMRect;
      const reading = () => host.querySelector("[data-chart-reading]")?.textContent ?? "";
      const dots = () => svg.querySelectorAll('circle[r="5"]').length;
      const pointer = (type: string, clientX: number, pointerType = "mouse") =>
        act(async () => {
          svg.dispatchEvent(new PointerEvent(type, { bubbles: true, clientX, pointerType }));
        });
      assert.match(reading(), last, `${name}: latest values without a selection`);
      assert.equal(dots(), 0, name);
      await pointer("pointermove", 0);
      assert.match(reading(), first, `${name}: values under the mouse`);
      assert.equal(dots(), 1, name);
      await pointer("pointerout", 0);
      assert.match(reading(), last, `${name}: mouse left`);
      await pointer("pointerdown", 0, "touch");
      await pointer("pointerout", 0, "touch");
      assert.match(reading(), first, `${name}: lifted finger keeps the values`);
      await act(async () => root.unmount());
    }
  });
});
