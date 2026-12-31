import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { QuoteStatusBanners } from "./components/QuoteStatusBanners";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { classifyRefresh } from "./refreshNotice";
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

function renderBanners(refreshReport: RefreshReport | null, unpricedCount: number): string {
  const refresh = refreshReport
    ? { banner: classifyRefresh(refreshReport), report: refreshReport }
    : null;
  return renderToStaticMarkup(
    createElement(I18nProvider, { initial: "de" },
      createElement(QuoteStatusBanners, {
        refresh,
        unpricedCount,
        canEdit: true,
        onDismissRefresh: () => undefined,
      }),
    ),
  );
}

function countMatches(html: string, pattern: RegExp): number {
  return html.match(pattern)?.length ?? 0;
}

describe("quote status banners", () => {
  it("renders one banner when a refresh completes with missing prices", () => {
    const html = renderBanners(
      report({
        pricesUpdated: 13,
        pricesFailed: 1,
        failedPrices: [{ instrument: "TEST00000001", reason: "HTTP 404" }],
      }),
      1,
    );
    const partial = de.market.refreshedPartial
      .replace("{updated}", "13")
      .replace("{requested}", "14")
      .replace("{missing}", "TEST00000001");
    const unpriced = de.holdings.unpricedOne.replace("{count}", "1");

    assert.match(html, new RegExp(partial.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.doesNotMatch(html, new RegExp(unpriced.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.equal(countMatches(html, /bg-gold-soft/g), 1);
    assert.equal(countMatches(html, /role="status"/g), 1);

    const afterDismiss = renderBanners(null, 1);
    assert.match(afterDismiss, new RegExp(unpriced.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.equal(countMatches(afterDismiss, /bg-gold-soft/g), 1);
  });

  it("renders one dismissible notice when every requested price refreshes", () => {
    const html = renderBanners(report(), 0);
    assert.match(html, new RegExp(de.market.refreshed.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.match(html, new RegExp(`aria-label="${de.common.dismiss}"`));
    assert.match(html, />×</);
    assert.equal(countMatches(html, /role="status"/g), 1);
    assert.doesNotMatch(html, /bg-gold-soft/);
    assert.doesNotMatch(html, new RegExp(de.holdings.unpricedOne.replace("{count}", "1")));

    const dismissed = renderBanners(null, 0);
    assert.equal(dismissed, "");
  });

  it("renders one persistent warning when positions are unpriced on load", () => {
    const html = renderBanners(null, 1);
    const unpriced = de.holdings.unpricedOne.replace("{count}", "1");
    assert.match(html, new RegExp(unpriced.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.equal(countMatches(html, /bg-gold-soft/g), 1);
    assert.equal(countMatches(html, /role="status"/g), 1);
    assert.doesNotMatch(html, new RegExp(`aria-label="${de.common.dismiss}"`));
    assert.doesNotMatch(html, new RegExp(de.market.refreshed.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.doesNotMatch(html, /TEST00000001/);
  });
});
