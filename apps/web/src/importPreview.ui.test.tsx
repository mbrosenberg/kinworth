import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { act } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { installTestDom } from "./installTestDom";

import { ImportPanel } from "./components/ImportPanel";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import type { AccountSnapshot, FamilyMember, ImportPreview } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

const accounts: AccountSnapshot[] = [
  {
    key: "Sample",
    kind: "broker",
    name: "Sample Depot",
    cashBalanceChf: "0",
    cashUpdatedAt: null,
    investedCost: null,
    marketValue: null,
    unrealizedPnl: null,
    realizedPnl: null,
    dividends: null,
    interest: null,
    transactionCount: 0,
    pricesComplete: true,
    cashLines: [],
    cashTotalBase: "0",
    ownerId: 1,
  },
];

function preview(overrides: Partial<ImportPreview> = {}): ImportPreview {
  return {
    brokerProfile: "Kinworth CSV",
    accountName: "Sample Depot",
    accountId: 1,
    accountWouldBeCreated: false,
    totalRows: 3,
    newRows: 2,
    duplicateRows: 1,
    skippedRows: 0,
    dateFrom: "2024-01-02",
    dateTo: "2024-06-01",
    securities: [{ isin: "IE00SYNTH001", symbol: null, name: "Sample Equity ETF", newRows: 2 }],
    warnings: [],
    sampleNewRows: [
      {
        date: "2024-01-02",
        type: "Buy",
        isin: "IE00SYNTH001",
        symbol: null,
        securityName: "Sample Equity ETF",
        amount: "20.15",
        currency: "CHF",
      },
    ],
    skipped: [],
    unknownCurrencies: [],
    ...overrides,
  };
}

function panel(props: {
  preview?: ImportPreview | null;
  onConfirm?: () => void;
  onCancelPreview?: () => void;
  onFile?: (file: File) => void;
}) {
  return createElement(
    ThemeProvider,
    null,
    createElement(I18nProvider, { initial: "de" },
      createElement(ImportPanel, {
        accountKey: "Sample",
        accounts,
        members,
        pending: false,
        previewing: false,
        preview: props.preview ?? null,
        fileName: props.preview ? "sample.csv" : null,
        onAccount: () => undefined,
        onCreateAccount: () => undefined,
        onFile: props.onFile ?? (() => undefined),
        onConfirm: props.onConfirm ?? (() => undefined),
        onCancelPreview: props.onCancelPreview ?? (() => undefined),
      }),
    ),
  );
}

function renderMarkup(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(node);
}

async function renderClient(node: ReturnType<typeof createElement>) {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(node);
  });
  return { host, root };
}

describe("CSV import preview", () => {
  it("renders the dry-run preview with counts, securities, and sample rows", () => {
    const html = renderMarkup(panel({ preview: preview() }));
    assert.ok(html.includes(de.import.previewTitle));
    assert.ok(html.includes(de.import.brokerProfile));
    assert.ok(html.includes("Kinworth CSV"));
    assert.ok(html.includes(de.import.targetAccount));
    assert.ok(html.includes("Sample Depot"));
    assert.ok(html.includes(de.import.period));
    assert.ok(html.includes(de.import.newRows));
    assert.ok(html.includes(de.import.duplicateRows));
    assert.ok(html.includes("IE00SYNTH001"));
    assert.ok(html.includes(de.import.sampleRows));
    assert.ok(html.includes(de.import.confirm));
    assert.ok(html.includes(de.import.cancel));
    assert.equal(html.includes(de.import.noNewRows), false);
  });

  it("disables confirm and explains when no new rows remain", () => {
    const html = renderMarkup(
      panel({
        preview: preview({
          newRows: 0,
          duplicateRows: 3,
          sampleNewRows: [],
          securities: [{ isin: "IE00SYNTH001", symbol: null, name: "Sample Equity ETF", newRows: 0 }],
        }),
      }),
    );
    assert.ok(html.includes(de.import.noNewRows));
    assert.match(html, /disabled/);
    assert.ok(html.includes(de.import.confirm));
  });

  it("shows skipped-row and currency warnings", () => {
    const html = renderMarkup(
      panel({
        preview: preview({
          skippedRows: 1,
          skipped: [{ line: 4, rowType: "Transfer" }],
          unknownCurrencies: ["USD"],
          warnings: [
            "Line 4: unsupported transaction type 'Transfer'",
            "Unknown currency 'USD': no cached FX rate is stored.",
          ],
        }),
      }),
    );
    assert.ok(html.includes(de.import.warnings));
    assert.ok(html.includes(de.import.skippedRow.replace("{line}", "4").replace("{type}", "Transfer")));
    assert.ok(html.includes(de.import.unknownCurrency.replace("{currency}", "USD")));
  });

  it("confirms or cancels the previewed import", async () => {
    let confirmed = 0;
    let cancelled = 0;
    const { host } = await renderClient(
      panel({
        preview: preview(),
        onConfirm: () => {
          confirmed += 1;
        },
        onCancelPreview: () => {
          cancelled += 1;
        },
      }),
    );
    const confirm = [...host.querySelectorAll("button")].find((button) => button.textContent === de.import.confirm);
    const cancel = [...host.querySelectorAll("button")].find((button) => button.textContent === de.import.cancel);
    assert.ok(confirm);
    assert.ok(cancel);
    assert.equal(confirm?.disabled, false);
    await act(async () => {
      confirm?.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    await act(async () => {
      cancel?.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.equal(confirmed, 1);
    assert.equal(cancelled, 1);
  });
});
