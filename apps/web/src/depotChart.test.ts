import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  chartScale,
  defaultHistorySeries,
  depotPillLabel,
  formatDepotAxisDate,
  rangePerformance,
} from "./depotChart";
import type { DepotAccountOption, DepotHistoryPoint } from "./types";

function point(date: string, market: string, invested: string): DepotHistoryPoint {
  return {
    date,
    marketValueChf: market,
    investedCapitalChf: invested,
    unrealizedPnlChf: "0",
    returnPct: "0",
  };
}

describe("depot chart helpers", () => {
  it("clamps the axis floor at zero when every series value is non-negative", () => {
    const scale = chartScale([point("2026-01-01", "10", "8"), point("2026-02-01", "12", "8")]);
    assert.ok(scale.min >= 0);
    assert.ok(scale.max > 12);
  });

  it("formats short ranges as day.month and long ranges with a year", () => {
    const intraYear = [{ date: "2026-03-01" }, { date: "2026-06-01" }];
    assert.equal(formatDepotAxisDate("2026-03-01", "3M", intraYear), "01.03.");
    const multiYear = [{ date: "2023-03-21" }, { date: "2026-12-21" }];
    assert.equal(formatDepotAxisDate("2023-03-21", "MAX", multiYear), "Mär 23");
    assert.equal(formatDepotAxisDate("2026-12-21", "1Y", intraYear), "21.12.26");
  });

  it("computes MAX return as gain versus invested capital, ignoring later deposits", () => {
    const change = rangePerformance(
      [point("2024-01-01", "1000", "800"), point("2025-06-01", "6000", "5000"), point("2026-12-21", "12000", "10000")],
      "MAX",
    );
    assert.deepEqual(change, { amount: "2000", percent: "20.0" });
  });

  it("computes MAX return from the latest market value minus invested capital", () => {
    const change = rangePerformance(
      [point("2025-12-21", "1000", "800"), point("2026-12-21", "1200", "800")],
      "MAX",
    );
    assert.deepEqual(change, { amount: "400", percent: "50.0" });
  });

  it("excludes deposits from a sub-period gain and uses Modified Dietz for the percent", () => {
    const change = rangePerformance(
      [point("2026-01-01", "1000", "800"), point("2026-06-01", "1600", "1300"), point("2026-12-21", "2200", "1800")],
      "1Y",
    );
    assert.deepEqual(change, { amount: "200", percent: "13.3" });
  });

  it("keeps a sub-period market-only change when invested capital is unchanged", () => {
    const change = rangePerformance(
      [point("2026-01-01", "1000", "800"), point("2026-02-01", "1200", "800")],
      "1M",
    );
    assert.deepEqual(change, { amount: "200", percent: "20.0" });
  });

  it("treats a mid-period depot start as gain versus ending invested capital", () => {
    const change = rangePerformance(
      [point("2026-06-01", "0", "0"), point("2026-09-01", "1100", "1000"), point("2026-12-21", "1200", "1000")],
      "6M",
    );
    assert.deepEqual(change, { amount: "200", percent: "20.0" });
  });

  it("excludes withdrawals from a sub-period loss", () => {
    const change = rangePerformance(
      [point("2026-01-01", "2000", "1500"), point("2026-12-21", "1200", "1000")],
      "YTD",
    );
    assert.deepEqual(change, { amount: "-300", percent: "-17.1" });
  });

  it("reports a sub-period market loss when no cash moved", () => {
    const change = rangePerformance(
      [point("2026-01-01", "1000", "800"), point("2026-03-01", "900", "800")],
      "3M",
    );
    assert.deepEqual(change, { amount: "-100", percent: "-10.0" });
  });

  it("reports a MAX loss versus invested capital after deposits", () => {
    const change = rangePerformance(
      [point("2024-01-01", "1000", "800"), point("2026-12-21", "9000", "10000")],
      "MAX",
    );
    assert.deepEqual(change, { amount: "-1000", percent: "-10.0" });
  });

  it("falls back to invested capital when Modified Dietz has a non-positive base", () => {
    const change = rangePerformance(
      [point("2026-01-01", "100", "300"), point("2026-12-21", "80", "100")],
      "1Y",
    );
    assert.deepEqual(change, { amount: "180", percent: "180.0" });
  });

  it("returns a zero MAX percent when ending invested capital is not positive", () => {
    const change = rangePerformance(
      [point("2024-01-01", "0", "0"), point("2026-12-21", "100", "0")],
      "MAX",
    );
    assert.deepEqual(change, { amount: "100", percent: "0.0" });
  });

  it("returns a zero sub-period percent when the depot never had invested capital", () => {
    const change = rangePerformance(
      [point("2026-01-01", "0", "0"), point("2026-12-21", "0", "0")],
      "1Y",
    );
    assert.deepEqual(change, { amount: "0", percent: "0.0" });
  });

  it("returns null when fewer than two points are available", () => {
    assert.equal(rangePerformance([], "MAX"), null);
    assert.equal(rangePerformance([point("2026-12-21", "1200", "1000")], "1Y"), null);
  });

  it("normalizes 1J and ALL when choosing MAX versus sub-period math", () => {
    const points = [point("2025-12-21", "1000", "800"), point("2026-12-21", "2200", "1800")];
    assert.deepEqual(rangePerformance(points, "1J"), { amount: "200", percent: "13.3" });
    assert.deepEqual(rangePerformance(points, "ALL"), { amount: "400", percent: "22.2" });
  });

  it("disambiguates colliding depot names with institution and pillar", () => {
    const accounts: DepotAccountOption[] = [
      { id: 1, key: "free-etf", name: "ETF", category: "free_assets", ownerId: 1, institution: "Broker Alpha" },
      { id: 2, key: "pension-etf", name: "ETF", category: "pillar3a", ownerId: 2, institution: "Broker Alpha" },
    ];
    const pillar = (category: string) => (category === "pillar3a" ? "Pillar 3a" : "Free assets");
    assert.equal(depotPillLabel(accounts[0], accounts, pillar), "Broker Alpha · ETF (Free assets)");
    assert.equal(depotPillLabel(accounts[1], accounts, pillar), "Broker Alpha · ETF (Pillar 3a)");
  });

  it("defaults to depot history when snapshots are scarce and depot trades exist", () => {
    assert.equal(defaultHistorySeries(1, true), "depots");
    assert.equal(defaultHistorySeries(4, true), "wealth");
    assert.equal(defaultHistorySeries(0, false), "wealth");
  });
});
