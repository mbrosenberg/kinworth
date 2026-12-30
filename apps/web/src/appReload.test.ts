import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  fetchReloadBundle,
  shouldReuseDepotFetch,
  shouldReuseHistoryFetch,
} from "./appReload";
import type { Dashboard, DepotHistoryQuery } from "./types";

function delayed<T>(value: T, started: string[], finished: string[], name: string, waitMs: number): Promise<T> {
  started.push(name);
  return new Promise((resolve) => {
    setTimeout(() => {
      finished.push(name);
      resolve(value);
    }, waitMs);
  });
}

describe("dashboard reload", () => {
  it("starts the six independent requests together", async () => {
    const started: string[] = [];
    const finished: string[] = [];
    const dashboard = { scope: null } as Dashboard;
    const filters: DepotHistoryQuery = { range: "1Y", category: "all", accountKey: null };
    const client = {
      loadDashboard: () => delayed(dashboard, started, finished, "dashboard", 30),
      listHistory: () => delayed([], started, finished, "history", 30),
      listWealthHistory: () => delayed({ points: [], gaps: [] }, started, finished, "wealth", 30),
      loadCashflow: () => delayed({} as never, started, finished, "cashflow", 30),
      historyStatus: () => delayed({} as never, started, finished, "status", 30),
      listDepotHistory: () => delayed({} as never, started, finished, "depot", 30),
    };

    const pending = fetchReloadBundle(client, null, filters);
    await new Promise((resolve) => setTimeout(resolve, 5));
    assert.deepEqual(started.sort(), ["cashflow", "dashboard", "depot", "history", "status", "wealth"]);
    assert.deepEqual(finished, []);
    const bundle = await pending;
    assert.equal(bundle.dashboard, dashboard);
    assert.equal(finished.length, 6);
  });

  it("leaves out the depot history while no view shows it", async () => {
    const client = {
      loadDashboard: async () => ({ scope: null }) as Dashboard,
      listHistory: async () => [],
      listWealthHistory: async () => ({ points: [], gaps: [] }),
      loadCashflow: async () => ({}) as never,
      historyStatus: async () => ({}) as never,
      listDepotHistory: () => assert.fail("the depot history must not load"),
    };
    assert.equal((await fetchReloadBundle(client, null, null)).depotHistory, null);
  });

  it("reuses history and depot results for the same dashboard snapshot", () => {
    const dashboard = { scope: null } as Dashboard;
    const other = { scope: null } as Dashboard;
    const filters: DepotHistoryQuery = { range: "1Y", category: "all", accountKey: null };
    assert.equal(shouldReuseHistoryFetch({ dashboard, person: 1 }, dashboard, 1), true);
    assert.equal(shouldReuseHistoryFetch({ dashboard, person: 1 }, dashboard, 2), false);
    assert.equal(shouldReuseHistoryFetch({ dashboard, person: 1 }, other, 1), false);
    assert.equal(shouldReuseDepotFetch({ dashboard, person: null, filters }, dashboard, null, filters), true);
    assert.equal(
      shouldReuseDepotFetch({ dashboard, person: null, filters }, dashboard, null, { ...filters, range: "1M" }),
      false,
    );
  });
});
