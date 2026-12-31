import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { filterDashboardForOwner } from "./portfolio";
import { brokerDashboard } from "./testData";
import type { Dashboard } from "./types";

function testDashboard(): Dashboard {
  return brokerDashboard({
    owners: [
      { ownerId: 1, name: "Person A", kind: "person", netWorth: "95", sharePct: "67.857142" },
      { ownerId: 2, name: "Person B", kind: "person", netWorth: "45", sharePct: "32.142857" },
    ],
  });
}

describe("per-person wealth filter", () => {
  it("keeps only one person's accounts, holdings, and totals", () => {
    const filtered = filterDashboardForOwner(testDashboard(), 1);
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
