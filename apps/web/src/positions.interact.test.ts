import { closeApp, failure, findButton, openApp, pageText, press, settle } from "./testApp";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { act } from "react";

import type { LedgerClient } from "./api";
import { de } from "./i18n/de";

async function openPosition(name: string) {
  const row = [...document.querySelectorAll("button")].find((item) => item.textContent?.includes(name));
  assert.ok(row, `no position ${name}`);
  await act(async () => row.click());
  await settle();
}

describe("the depot chart of an account", () => {
  afterEach(closeApp);

  it("can be refreshed again after a change of the range during a refresh", async () => {
    let answerRefresh: () => void = () => undefined;
    const depot = (demo: LedgerClient) => demo.listDepotHistory({ range: "1Y", category: "all", accountKey: null });
    await openApp((request, demo) =>
      request.path === "/api/history/depots/refresh"
        ? new Promise((resolve) => {
            answerRefresh = () => resolve(depot(demo));
          })
        : undefined,
    );
    await press(de.wealthHome.freeTitle);
    await press(de.wealthHome.openPositions);
    await press(de.depot.load);
    assert.equal(findButton(de.depot.loading)?.disabled, true);
    await press(de.depot.rangeMax);
    await act(async () => answerRefresh());
    await settle();
    assert.equal(findButton(de.depot.load)?.disabled, false);
  });
});

describe("the open position", () => {
  afterEach(closeApp);

  it("shows a coin with its price form and its actions", async () => {
    await openApp();
    await press(de.wealthHome.positionsTitle);
    await openPosition("Bitcoin");
    assert.ok(pageText().includes(de.detailPrice.title));
    assert.ok(findButton(de.detail.edit));
    assert.ok(findButton(de.detail.delete));
  });

  it("names the currency of a price while its detail loads", async () => {
    await openApp((request) => (request.path === "/api/positions/detail" ? new Promise(() => undefined) : undefined));
    await press(de.wealthHome.positionsTitle);
    await openPosition("Sample Equity ETF");
    assert.match(pageText(), /USD 11\.00/);
    assert.doesNotMatch(pageText(), /CHF 11\.00/);
  });

  it("is the one that was opened last, whatever answer comes last", async () => {
    let answerBitcoin: () => void = () => undefined;
    const requests = await openApp((request, demo) => {
      if (request.method === "DELETE") {
        return new Response(null, { status: 204 });
      }
      if (request.path === "/api/positions/detail" && request.query.get("instrument") === "1") {
        return new Promise((resolve) => {
          answerBitcoin = () =>
            resolve(demo.getPositionDetail({ kind: "crypto", accountKey: "Spot Wallet", instrument: "1" }));
        });
      }
      return undefined;
    });
    await press(de.wealthHome.positionsTitle);
    await openPosition("Bitcoin");
    await openPosition("Ethereum");
    assert.ok(findButton(de.detail.delete));
    await act(async () => answerBitcoin());
    await settle();
    assert.match(document.querySelector("section h3")?.textContent ?? "", /Ethereum/);
    await press(de.detail.delete);
    assert.deepEqual(
      requests.filter((request) => request.method === "DELETE").map((request) => request.path),
      ["/api/crypto/2"],
    );
    assert.ok(!pageText().includes(de.errors.generic));
  });

  it("closes when the deleted ISIN link leaves nothing of it", async () => {
    const link = { fromIsin: "IE00SYNTH002", toIsin: "IE00SYNTH003", note: null, createdAt: "2024-06-01T00:00:00Z" };
    let linked = true;
    await openApp(async (request, demo) => {
      if (request.method === "DELETE") {
        linked = false;
        return new Response(null, { status: 204 });
      }
      if (request.path === "/api/isin-aliases") {
        return linked ? [link] : [];
      }
      if (!linked && request.path === "/api/positions/detail") {
        return failure("unknown_security", 404);
      }
      if (!linked && request.path === "/api/portfolio") {
        const dashboard = await demo.loadDashboard(null);
        return { ...dashboard, holdings: dashboard.holdings.filter((row) => row.isin !== link.toIsin) };
      }
      return undefined;
    });
    await press(de.wealthHome.positionsTitle);
    await openPosition("Sample World ETF");
    await press(de.detailAlias.remove);
    assert.ok(pageText().includes(de.undo.saved));
    assert.ok(!pageText().includes(de.errors.unknown_security));
    assert.ok(!pageText().includes("Sample World ETF"));
  });
});
