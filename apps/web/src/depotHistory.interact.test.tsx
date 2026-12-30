import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { JSDOM } from "jsdom";
import { createElement, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { act } from "react";

import { DepotHistoryPanel } from "./components/DepotHistoryPanel";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import type { DepotHistory, DepotHistoryQuery } from "./types";

function installDom() {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const dom = new JSDOM("<!doctype html><html><body></body></html>", { url: "http://localhost/" });
  const { window } = dom;
  Object.defineProperty(globalThis, "window", { value: window, configurable: true });
  Object.defineProperty(globalThis, "document", { value: window.document, configurable: true });
  Object.defineProperty(globalThis, "navigator", { value: window.navigator, configurable: true });
  Object.defineProperty(globalThis, "HTMLElement", { value: window.HTMLElement, configurable: true });
  Object.defineProperty(globalThis, "Node", { value: window.Node, configurable: true });
  Object.defineProperty(globalThis, "MutationObserver", { value: window.MutationObserver, configurable: true });
  Object.defineProperty(globalThis, "getComputedStyle", { value: window.getComputedStyle.bind(window), configurable: true });
  Object.defineProperty(globalThis, "requestAnimationFrame", {
    value: (callback: FrameRequestCallback) => setTimeout(() => callback(0), 0),
    configurable: true,
  });
}

function series(range: string, market: string, ownerId: number | null = null): DepotHistory {
  return {
    range,
    category: "all",
    accountId: null,
    accountKey: null,
    ownerId,
    asOf: "2026-12-21",
    points: [
      {
        date: "2026-11-21",
        marketValueChf: "900",
        investedCapitalChf: "800",
        unrealizedPnlChf: "100",
        returnPct: "12.5",
      },
      {
        date: "2026-12-21",
        marketValueChf: market,
        investedCapitalChf: "800",
        unrealizedPnlChf: String(Number(market) - 800),
        returnPct: "25",
      },
    ],
    summary: {
      marketValueChf: market,
      investedCapitalChf: "800",
      unrealizedPnlChf: String(Number(market) - 800),
      returnPct: "25",
    },
    coverage: {
      historicalFetched: true,
      marketSeriesCount: 1,
      fallbackCount: 0,
      fallbackPositions: [],
    },
    accounts: [
      { id: 1, key: "free-etf", name: "ETF", category: "free_assets", ownerId: 1, institution: "Broker Alpha" },
      { id: 2, key: "pension-etf", name: "ETF", category: "pillar3a", ownerId: 2, institution: "Broker Alpha" },
    ],
  };
}

const RANGE_VALUES: Record<string, string> = {
  "1M": "1100",
  "3M": "1300",
  "6M": "1500",
  YTD: "1700",
  "1Y": "1900",
  MAX: "2100",
};

function Harness({
  ownerId = null,
  delayMs = 0,
}: {
  ownerId?: number | null;
  delayMs?: number;
}) {
  const [filters, setFilters] = useState<DepotHistoryQuery>({
    range: "1Y",
    category: "all",
    accountKey: null,
    ownerId,
  });
  const [depot, setDepot] = useState<DepotHistory | null>(series("1Y", RANGE_VALUES["1Y"], ownerId));
  const [loading, setLoading] = useState(false);
  return createElement(DepotHistoryPanel, {
    depot,
    filters,
    baseCurrency: "CHF",
    loading,
    onFilters: (next) => {
      setFilters(next);
      setLoading(true);
      const range = next.range ?? "1Y";
      window.setTimeout(() => {
        const scoped =
          next.accountKey === "pension-etf"
            ? { ...series(range, "700", ownerId), accountKey: "pension-etf", category: "all" }
            : next.category === "pillar3a"
              ? { ...series(range, "800", ownerId), category: "pillar3a" }
              : series(range, RANGE_VALUES[range] ?? "1900", ownerId);
        setDepot(scoped);
        setLoading(false);
      }, delayMs);
    },
  });
}

async function renderClient(node: ReturnType<typeof createElement>) {
  installDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
  });
  return { host, root };
}

function clickLabel(host: HTMLElement, label: string) {
  const button = [...host.querySelectorAll("button")].find((item) => item.textContent === label);
  assert.ok(button, `missing button ${label}`);
  button.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
}

describe("depot history interactions", () => {
  it("renders the exact range after each click with no one-click lag", async () => {
    const { host } = await renderClient(createElement(Harness, { delayMs: 5 }));
    for (const range of ["1M", "3M", "6M", "YTD", "1J", "Max"]) {
      await act(async () => {
        clickLabel(host, range);
      });
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 20));
      });
      const pressed = host.querySelector('[aria-pressed="true"]');
      const rangeButtons = [...host.querySelectorAll("button")].filter((item) =>
        ["1M", "3M", "6M", "YTD", "1J", "Max"].includes(item.textContent ?? ""),
      );
      const active = rangeButtons.find((item) => item.getAttribute("aria-pressed") === "true");
      assert.equal(active?.textContent, range);
      const key = range === "1J" ? "1Y" : range === "Max" ? "MAX" : range;
      const formatted = `${RANGE_VALUES[key].replace(/\B(?=(\d{3})+(?!\d))/g, "'")}.00`;
      assert.match(host.innerHTML, new RegExp(formatted.replace(".", "\\.")));
      if (range === "Max") {
        assert.ok(host.innerHTML.includes(de.depot.performanceHintMax));
      } else {
        assert.ok(host.innerHTML.includes(de.depot.performanceHintPeriod));
      }
      void pressed;
    }
  });

  it("ignores a slower previous range response after rapid clicks", async () => {
    installDom();
    const host = document.createElement("div");
    document.body.appendChild(host);
    const root = createRoot(host);
    function Race() {
      const [filters, setFilters] = useState<DepotHistoryQuery>({ range: "1Y", category: "all", accountKey: null, ownerId: null });
      const [depot, setDepot] = useState<DepotHistory | null>(series("1Y", "1900"));
      const latest = useRef(0);
      return createElement(DepotHistoryPanel, {
        depot,
        filters,
        baseCurrency: "CHF",
        onFilters: (next) => {
          setFilters(next);
          const range = next.range ?? "1Y";
          const requestId = latest.current + 1;
          latest.current = requestId;
          const wait = range === "1M" ? 40 : 5;
          window.setTimeout(() => {
            if (requestId !== latest.current) {
              return;
            }
            setDepot(series(range, RANGE_VALUES[range] ?? "1900"));
          }, wait);
        },
      });
    }
    await act(async () => {
      root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, createElement(Race))));
    });
    await act(async () => {
      clickLabel(host, "1M");
      clickLabel(host, "3M");
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 60));
    });
    assert.match(host.innerHTML, /1'300\.00/);
    assert.doesNotMatch(host.innerHTML, /1'100\.00/);
  });

  it("aggregates household depots and keeps both colliding pills", async () => {
    const { host } = await renderClient(createElement(Harness, { ownerId: null, delayMs: 5 }));
    assert.match(host.innerHTML, /Broker Alpha · ETF \(Freies/);
    assert.match(host.innerHTML, /Broker Alpha · ETF \(Säule 3a\)/);
    assert.equal([...host.querySelectorAll("button")].filter((item) => (item.textContent ?? "").includes("ETF")).length, 2);
    await act(async () => {
      clickLabel(host, "Säule 3a");
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.equal(
      [...host.querySelectorAll("button")].find((item) => item.textContent === "Säule 3a")?.getAttribute("aria-pressed"),
      "true",
    );
    assert.match(host.innerHTML, /800\.00/);
    await act(async () => {
      clickLabel(host, "Broker Alpha · ETF (Säule 3a)");
    });
    await act(async () => {
      await new Promise((resolve) => setTimeout(resolve, 20));
    });
    assert.equal(
      [...host.querySelectorAll("button")].find((item) => item.textContent === "Broker Alpha · ETF (Säule 3a)")?.getAttribute(
        "aria-pressed",
      ),
      "true",
    );
    assert.match(host.innerHTML, /data-depot-account="pension-etf"/);
    assert.match(host.innerHTML, /Marktwert<\/p><p class="mt-2 font-serif text-2xl tracking-tight">700\.00 CHF/);
  });
});
