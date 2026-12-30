import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";

import { HistoryView } from "./components/HistoryView";
import { HubCashHistory } from "./components/HubCashHistory";
import { WealthGapsNote } from "./components/WealthGapsNote";
import { WealthHome } from "./components/WealthHome";
import { completenessRuns, rangeDelta, scrubIndex, timePositions, timeTicks } from "./historyChart";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { installTestDom } from "./installTestDom";
import { wealthTotals } from "./pillars";
import { createPreviewClient } from "./preview";
import { ThemeProvider } from "./theme";
import type { AccountSnapshot, CashEntry, WealthGap, WealthPoint } from "./types";

type Node = ReturnType<typeof createElement>;

const wrap = (node: Node) => createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node));
const render = (node: Node) => renderToStaticMarkup(wrap(node));

function point(snapshotDate: string, totalNetWorth: string, complete = true): WealthPoint {
  return { snapshotDate, totalNetWorth, freeAssets: totalNetWorth, pillar3a: "0", pillar2: "0", complete };
}

const gap: WealthGap = { kind: "account", accountKey: "Savings", name: "Savings", knownFrom: "2023-01-01" };

describe("wealth chart scale", () => {
  it("places points by date, not by their position in the list", () => {
    const points = [point("2024-01-01", "1"), point("2024-01-02", "2"), point("2024-01-11", "3")];
    assert.deepEqual(timePositions(points), [0, 0.1, 1]);
    assert.deepEqual(timePositions([points[0]]), [0]);
  });

  it("spreads the ticks over the period and never repeats a day", () => {
    const year = timeTicks([point("2024-01-01", "1"), point("2024-12-31", "2")], 3);
    assert.deepEqual(year.map((tick) => tick.date), ["2024-01-01", "2024-07-02", "2024-12-31"]);
    assert.equal(timeTicks([point("2024-01-01", "1"), point("2024-01-02", "2")], 5).length, 2);
    assert.deepEqual(timeTicks([], 5), []);
  });

  it("selects the nearest date under the pointer", () => {
    const chart = { viewWidth: 100, viewHeight: 100, padX: 0 };
    const bounds = { left: 0, width: 100, height: 100 };
    const at = (x: number) => scrubIndex(x, bounds, 3, chart, [0, 0.1, 1]);
    assert.deepEqual([-5, 4, 6, 54, 56, 200].map(at), [0, 0, 1, 1, 2, 2]);
  });
});

describe("incomplete days", () => {
  const points = [
    point("2022-06-01", "100", false),
    point("2022-12-01", "110", false),
    point("2023-01-01", "1000"),
    point("2023-06-01", "1100"),
  ];

  it("splits the line where the last balance becomes known", () => {
    assert.deepEqual(completenessRuns(points), [
      { complete: false, from: 0, to: 2 },
      { complete: true, from: 2, to: 3 },
    ]);
  });

  it("does not report a balance that becomes known as a gain", () => {
    assert.deepEqual(rangeDelta(points), { amount: "100", percent: "10.0", from: "2023-01-01" });
    assert.equal(rangeDelta(points.slice(0, 2)), null);
  });

  it("names what is missing, and only while an incomplete day is visible", () => {
    const note = render(createElement(WealthGapsNote, { points, gaps: [gap] }));
    assert.match(note, /Savings vor 01\.01\.2023/);
    assert.ok(note.includes(de.wealthGaps.fix));
    assert.equal(render(createElement(WealthGapsNote, { points: points.slice(2), gaps: [gap] })), "");
  });

  it("draws them dashed on the overview and on the history page", async () => {
    const dashboard = await createPreviewClient().loadDashboard(null);
    const totals = wealthTotals(dashboard);
    const wealth = { points, gaps: [gap] };
    const none = () => undefined;
    const home = render(
      createElement(WealthHome, {
        dashboard,
        totals,
        wealth,
        monthlyOpen: false,
        monthLabel: "Juni",
        onOpenBucket: none,
        onOpenPositions: none,
        onOpenHistory: none,
      }),
    );
    assert.match(home, new RegExp(`aria-pressed="true"[^>]*>${de.history.rangeAll}<`));
    assert.match(home, /stroke-dasharray="6 6"/);
    assert.match(home, />Jun 2022</);
    for (const initialMode of ["pillars", "total"] as const) {
      const page = render(
        createElement(HistoryView, {
          points: [],
          wealth,
          totals,
          status: null,
          baseCurrency: "CHF",
          pendingMark: false,
          pendingImport: false,
          initialMode,
          onImport: none,
          onMarkMonthly: none,
        }),
      );
      assert.match(page, /stroke-dasharray="5 6"/, initialMode);
      assert.match(page, /seit 01\.01\.2023/, initialMode);
    }
  });
});

describe("earlier balances", () => {
  const account = {
    key: "Savings",
    kind: "cash",
    cashHistory: [
      { currency: "CHF", validFrom: "2023-01-01", amount: "1000" },
      { currency: "CHF", validFrom: "2024-01-01", amount: "1200" },
    ],
  } as unknown as AccountSnapshot;

  it("saves a dated balance and rejects a future one", async () => {
    installTestDom();
    const host = document.createElement("div");
    document.body.appendChild(host);
    const saved: CashEntry[] = [];
    const deleted: CashEntry[] = [];
    const root = createRoot(host);
    await act(async () => {
      root.render(
        wrap(
          createElement(HubCashHistory, {
            account,
            pending: false,
            onSave: (_key, entry) => void saved.push(entry),
            onDelete: (_key, entry) => void deleted.push(entry),
          }),
        ),
      );
    });
    const rows = [...host.querySelectorAll("li p")].map((row) => row.textContent ?? "");
    assert.match(rows[0], /01\.01\.2024/);
    const [date, , amount] = [...host.querySelectorAll("input")];
    const type = async (input: HTMLInputElement, value: string) => {
      await act(async () => {
        Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set?.call(input, value);
        input.dispatchEvent(new Event("input", { bubbles: true }));
      });
    };
    const submit = () =>
      act(async () => {
        host.querySelector("form")?.dispatchEvent(new Event("submit", { bubbles: true, cancelable: true }));
      });
    await type(date, "2999-01-01");
    await type(amount, "1'500,50");
    await submit();
    assert.equal(saved.length, 0);
    assert.ok(host.textContent?.includes(de.hub.cashHistoryInvalid));
    await type(date, "2022-01-01");
    await submit();
    assert.deepEqual(saved, [{ validFrom: "2022-01-01", currency: "CHF", amount: "1500.50" }]);
    await act(async () => {
      host.querySelector<HTMLButtonElement>("li button")?.click();
    });
    assert.equal(deleted[0]?.validFrom, "2024-01-01");
    await act(async () => root.unmount());
  });

  it("keeps the current balance of the preview on its latest entry", async () => {
    const client = createPreviewClient();
    const find = async () => {
      const { accounts } = await client.loadDashboard(null);
      const found = accounts.find((item) => item.kind === "cash" && item.category !== "pillar2");
      assert.ok(found);
      return found;
    };
    const { key, cashBalanceChf } = await find();
    await client.saveCashEntry(key, { currency: "CHF", validFrom: "2001-01-01", amount: "5" });
    assert.equal((await find()).cashBalanceChf, cashBalanceChf);
    assert.ok((await find()).cashHistory?.some((entry) => entry.validFrom === "2001-01-01"));
    await client.deleteCashEntry(key, "CHF", "2001-01-01");
    await assert.rejects(client.deleteCashEntry(key, "CHF", "2001-01-01"), { code: "unknown_cash_entry" });
  });
});
