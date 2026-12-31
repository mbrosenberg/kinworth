import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { allocationOf } from "./allocation";
import { createPreviewClient } from "./preview";
import type { Dashboard, SecurityProfile } from "./types";

const PROFILES: SecurityProfile[] = [
  { isin: "IE00SYNTH001", assetClass: "stocks_world", guessed: false, terPct: "0.2" },
  { isin: "IE00SYNTH002", assetClass: "bonds", guessed: true, terPct: null },
];

/** Two depots hold the first security, and one coin counts as crypto. */
async function dashboard(): Promise<Dashboard> {
  const demo = await createPreviewClient().loadDashboard(null);
  const [holding] = demo.holdings;
  const [coin] = demo.crypto;
  const row = (isin: string, marketValue: string | null, priceCurrency: string, closed = false) => ({
    ...holding,
    isin,
    securityName: isin,
    marketValue,
    priceCurrency,
    closed,
  });
  return {
    ...demo,
    holdings: [
      row("IE00SYNTH001", "300", "USD"),
      row("IE00SYNTH001", "200", "USD"),
      row("IE00SYNTH002", "400", "CHF"),
      row("IE00SYNTH003", null, "EUR"),
      row("IE00SYNTH002", "999", "CHF", true),
    ],
    crypto: [{ ...coin, marketValue: "100", priceCurrency: "USD" }],
  };
}

describe("allocation", () => {
  it("adds up the open positions by class and currency", async () => {
    const result = allocationOf(await dashboard(), { securities: PROFILES, targets: [] });
    assert.equal(result.total, 1000);
    assert.equal(result.unpriced, 1);
    assert.deepEqual(
      result.rows.map((row) => [row.assetClass, row.value, row.share, row.target, row.toTarget]),
      [
        ["stocks_world", 500, 0.5, null, null],
        ["bonds", 400, 0.4, null, null],
        ["crypto", 100, 0.1, null, null],
      ],
    );
    assert.deepEqual(result.currencies, [
      { currency: "USD", share: 0.6 },
      { currency: "CHF", share: 0.4 },
    ]);
  });

  it("says what is missing to the target, also for a class that is not held", async () => {
    const { rows } = allocationOf(await dashboard(), {
      securities: PROFILES,
      targets: [
        { assetClass: "stocks_world", pct: "60" },
        { assetClass: "stocks_swiss", pct: "40" },
      ],
    });
    assert.deepEqual(
      rows.map((row) => [row.assetClass, row.target, row.toTarget]),
      [
        ["stocks_world", 0.6, 100],
        ["stocks_swiss", 0.4, 400],
        ["bonds", 0, -400],
        ["crypto", 0, -100],
      ],
    );
  });

  it("averages the fund costs over the positions that have them", async () => {
    const { costs, securities } = allocationOf(await dashboard(), { securities: PROFILES, targets: [] });
    assert.deepEqual(costs, { perYear: 1, averagePct: 0.2, unknown: 2 });
    assert.deepEqual(
      securities.map((security) => [security.isin, security.value]),
      [
        ["IE00SYNTH001", 500],
        ["IE00SYNTH002", 400],
        ["IE00SYNTH003", null],
      ],
    );
  });

  it("has no shares without any position", async () => {
    const empty = { ...(await dashboard()), holdings: [], crypto: [] };
    const result = allocationOf(empty, { securities: PROFILES, targets: [] });
    assert.deepEqual([result.total, result.rows, result.currencies], [0, [], []]);
    assert.equal(result.costs.averagePct, 0);
  });
});
