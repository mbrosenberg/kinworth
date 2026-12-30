import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { classifyRefresh, shouldShowUnpricedBanner } from "./refreshNotice";
import type { RefreshReport } from "./types";

function report(overrides: Partial<RefreshReport> = {}): RefreshReport {
  return {
    listingsResolved: 0,
    pricesUpdated: 2,
    pricesSkipped: 0,
    pricesFailed: 0,
    cryptoUpdated: 0,
    cryptoSkipped: 0,
    cryptoFailed: 0,
    fxUpdated: 2,
    fxFailed: 0,
    pricesAsOf: "2024-06-01",
    fxAsOf: "2024-06-01",
    failedPrices: [],
    failedCrypto: [],
    fxOk: true,
    fxError: null,
    ...overrides,
  };
}

describe("refresh banners", () => {
  it("treats a complete price and FX refresh as success", () => {
    const banner = classifyRefresh(report());
    assert.equal(banner.kind, "success");
    assert.equal(banner.updated, 2);
    assert.equal(banner.requested, 2);
  });

  it("treats an empty book with successful FX as success", () => {
    const banner = classifyRefresh(
      report({
        pricesUpdated: 0,
        fxUpdated: 2,
      }),
    );
    assert.equal(banner.kind, "success");
    assert.equal(banner.requested, 0);
  });

  it("reports a partial refresh when some prices fail", () => {
    const banner = classifyRefresh(
      report({
        pricesUpdated: 11,
        pricesFailed: 1,
        failedPrices: [{ instrument: "IE00SYNTH099", reason: "HTTP 404" }],
      }),
    );
    assert.equal(banner.kind, "partial");
    assert.equal(banner.updated, 11);
    assert.equal(banner.requested, 12);
    assert.deepEqual(banner.missing, ["IE00SYNTH099"]);
  });

  it("reports a total failure when no requested price could be fetched", () => {
    const banner = classifyRefresh(
      report({
        pricesUpdated: 0,
        pricesFailed: 2,
        failedPrices: [
          { instrument: "IE00SYNTH001", reason: "no listing" },
          { instrument: "IE00SYNTH002", reason: "HTTP 404" },
        ],
      }),
    );
    assert.equal(banner.kind, "failed");
    assert.deepEqual(banner.missing, ["IE00SYNTH001", "IE00SYNTH002"]);
  });

  it("hides the persistent unpriced warning while a refresh already names missing prices", () => {
    const banner = classifyRefresh(
      report({
        pricesUpdated: 13,
        pricesFailed: 1,
        failedPrices: [{ instrument: "TEST00000001", reason: "HTTP 404" }],
      }),
    );
    assert.equal(shouldShowUnpricedBanner(1, banner), false);
    assert.equal(shouldShowUnpricedBanner(1, null), true);
  });

  it("keeps the persistent unpriced warning when a refresh only reports an FX failure", () => {
    const banner = classifyRefresh(
      report({
        fxFailed: 1,
        fxOk: false,
        fxError: "timeout",
      }),
    );
    assert.equal(banner.missing.length, 0);
    assert.equal(shouldShowUnpricedBanner(1, banner), true);
  });
});
