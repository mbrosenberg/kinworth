import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { PositionDetail } from "./components/PositionDetail";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { incomingAliases, successorChoices } from "./isinAlias";
import type { IsinAliasView, PositionDetail as Detail } from "./types";

const detail: Detail = {
  kind: "security",
  name: "Sample New Fund",
  instrument: "IE00NEW00002",
  accountKey: "Freies",
  accountName: "Freies",
  nativeCurrency: "CHF",
  quantity: "12",
  avgCostNative: "13.333",
  avgCostBase: "13.333",
  costBasisNative: "160",
  costBasisBase: "160",
  price: "30",
  priceDate: "2024-06-01",
  priceSource: "manual",
  fxRate: "1",
  fxPair: "CHF/CHF",
  marketValueNative: "360",
  marketValueBase: "360",
  unrealizedPnl: "200",
  unrealizedPnlPct: "125",
  realizedPnl: "35",
  dividends: "0",
  portfolioWeightPct: "10",
  missingPrice: false,
  missingFx: false,
  editable: false,
  ticker: "NEWF",
  listingExchange: "SW",
  listingCurrency: "CHF",
  listingSource: "manual",
  transactions: [],
};

const aliases: IsinAliasView[] = [
  {
    fromIsin: "IE00OLD00001",
    toIsin: "IE00NEW00002",
    note: "fund merger",
    createdAt: "2024-06-01T00:00:00Z",
  },
];

function renderDetail(): string {
  return renderToStaticMarkup(
    createElement(I18nProvider, { initial: "de" },
      createElement(PositionDetail, {
        detail,
        baseCurrency: "CHF",
        pendingTicker: false,
        pendingPrice: false,
        aliases,
        portfolioIsins: ["IE00OLD00001", "IE00NEW00002", "IE00SYNTH003"],
        onEdit: () => undefined,
        onDelete: () => undefined,
        onSaveTicker: () => undefined,
        onSavePrice: () => undefined,
        onSaveAlias: () => undefined,
        onDeleteAlias: () => undefined,
      }),
    ),
  );
}

describe("ISIN alias controls", () => {
  it("keeps German merge copy", () => {
    assert.equal(de.detailAlias.title, "Mit anderer ISIN zusammenf\u00fchren (Fondswechsel)");
    assert.equal(incomingAliases(aliases, "IE00NEW00002")[0]?.fromIsin, "IE00OLD00001");
    assert.deepEqual(successorChoices(["IE00NEW00002", "IE00SYNTH003"], "IE00NEW00002"), [
      "IE00SYNTH003",
    ]);
  });

  it("renders the merge section in German", () => {
    const html = renderDetail();
    assert.match(html, new RegExp(de.detailAlias.title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.match(html, new RegExp(de.detailTicker.title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.match(html, new RegExp(de.detailPrice.title.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
    assert.match(html, /IE00OLD00001/);
    assert.match(html, new RegExp(de.detailAlias.remove.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  });
});
