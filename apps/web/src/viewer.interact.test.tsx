import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { JSDOM } from "jsdom";
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";

import { App } from "./App";
import type { LedgerClient } from "./api";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { createPreviewClient } from "./preview";
import type { Role } from "./roles";
import { ThemeProvider } from "./theme";
import type { PositionQuery } from "./types";

const originalFetch = globalThis.fetch;

function installDom() {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const { window } = new JSDOM("<!doctype html><html><body></body></html>", { url: "http://localhost/" });
  for (const [name, value] of Object.entries({
    window,
    document: window.document,
    navigator: window.navigator,
    HTMLElement: window.HTMLElement,
    Node: window.Node,
    MutationObserver: window.MutationObserver,
    getComputedStyle: window.getComputedStyle.bind(window),
    requestAnimationFrame: (callback: FrameRequestCallback) => setTimeout(() => callback(0), 0),
  })) {
    Object.defineProperty(globalThis, name, { value, configurable: true });
  }
}

/** What the server answers to a `GET`, with the data of the demo. */
async function answer(demo: LedgerClient, url: URL): Promise<unknown> {
  switch (url.pathname) {
    case "/api/portfolio":
      return demo.loadDashboard(null);
    case "/api/cashflow":
      return demo.loadCashflow();
    case "/api/history":
      return demo.listHistory(null);
    case "/api/history/wealth":
      return demo.listWealthHistory(null);
    case "/api/history/status":
      return demo.historyStatus();
    case "/api/history/depots": {
      const depots = await demo.listDepotHistory({ range: "1Y", category: "all", accountKey: null });
      // Prices of earlier days are missing, so someone who may edit loads them at once.
      return { ...depots, coverage: { ...depots.coverage, historicalFetched: false } };
    }
    case "/api/positions/detail":
      return demo.getPositionDetail(Object.fromEntries(url.searchParams) as unknown as PositionQuery);
    case "/api/isin-aliases":
      return [];
    case "/api/projection/horizon":
      return { horizonYears: 6, persisted: true };
    default:
      throw new Error(`unexpected request ${url.pathname}`);
  }
}

describe("the read-only role", () => {
  let root: Root | null = null;

  afterEach(async () => {
    await act(async () => root?.unmount());
    root = null;
    globalThis.fetch = originalFetch;
  });

  /** Open the app and return the page and every request that is not a `GET`. */
  async function open(role: Role) {
    installDom();
    const demo = createPreviewClient();
    const changes: string[] = [];
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), "http://localhost");
      if (init?.method && init.method !== "GET") {
        changes.push(`${init.method} ${url.pathname}`);
        return Response.json({ code: "read_only", detail: "" }, { status: 403 });
      }
      if (url.pathname === "/api/health") {
        return Response.json({
          ok: true,
          state: "unlocked",
          authenticated: true,
          authRequired: true,
          vaultKeyMode: "local_password",
          user: { id: "id-1", username: "person.a", displayName: "Person A", role, authMode: "local", email: null },
        });
      }
      return Response.json(await answer(demo, url));
    }) as typeof fetch;
    const host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    await act(async () => {
      root?.render(
        createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, createElement(App))),
      );
    });
    await settle();
    return { changes };
  }

  async function settle() {
    for (let round = 0; round < 5; round += 1) {
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 5));
      });
    }
  }

  function buttons(): HTMLButtonElement[] {
    return [...document.querySelectorAll("button")];
  }

  async function press(label: string) {
    const button = buttons().find((item) => item.textContent?.includes(label) || item.getAttribute("aria-label") === label);
    assert.ok(button, `no button "${label}"`);
    await act(async () => button.click());
    await settle();
  }

  /** Visit every page and return the labels of the buttons there. */
  async function visitEverything(): Promise<Set<string>> {
    const labels = new Set<string>();
    const note = () => {
      for (const button of buttons()) {
        labels.add((button.textContent ?? "").replace("›", "").trim());
      }
    };
    note();
    for (const bucket of [
      de.wealthHome.freeTitle,
      de.wealthHome.pillar3aTitle,
      de.wealthHome.pillar2Title,
      de.wealthHome.reservesTitle,
      de.wealthHome.propertyTitle,
    ]) {
      await press(bucket);
      note();
      if (buttons().some((button) => button.textContent === de.wealthHome.openPositions)) {
        await press(de.wealthHome.openPositions);
        note();
        await press(de.accountDrawer.close);
      }
      await press(de.wealthHome.back);
    }
    await press(de.wealthHome.positionsTitle);
    const position = document.querySelector<HTMLButtonElement>("section button[aria-expanded=false]");
    assert.ok(position);
    await act(async () => position.click());
    await settle();
    assert.match(document.body.textContent ?? "", new RegExp(de.detail.history));
    note();
    await press(de.wealthHome.positionsBack);
    await press(de.wealthHome.historyTitle);
    note();
    await press(de.depot.seriesDepots);
    note();
    await press(de.depot.seriesWealth);
    note();
    await press(de.view.cashflow);
    for (const tab of buttons().filter((button) => /\(\d+\)/.test(button.textContent ?? ""))) {
      await act(async () => tab.click());
      note();
    }
    await press(de.cashflow.incomesTab);
    note();
    await press(de.view.mortgage);
    note();
    await press(de.view.planning);
    note();
    await press(de.header.profile);
    note();
    return labels;
  }

  const editing = [
    de.wealthHome.updateCapture,
    de.wealthHome.importCsv,
    de.wealthHome.save,
    de.accountDrawer.editCash,
    de.detailTicker.save,
    de.detailPrice.save,
    de.timeline.importHistory,
    de.timeline.markMonthly,
    de.depot.load,
    de.cashflow.edit,
    de.cashflow.delete,
    de.header.refresh,
    de.header.manage,
    de.header.lockVault,
  ];

  it("shows every page without a control or a request that changes something", async () => {
    const { changes } = await open("viewer");
    const labels = await visitEverything();
    assert.deepEqual(
      editing.filter((label) => labels.has(label)),
      [],
    );
    assert.deepEqual(changes, []);
    assert.ok(labels.has(de.header.logout));
    assert.match(document.body.textContent ?? "", new RegExp(de.auth.roleViewer));
  });

  it("keeps the planning horizon of a viewer in the browser", async () => {
    const { changes } = await open("viewer");
    await press(de.view.planning);
    await press("10");
    assert.deepEqual(changes, []);
  });

  it("leaves everything in place for a member", async () => {
    const { changes } = await open("member");
    const labels = await visitEverything();
    assert.deepEqual(
      editing.filter((label) => !labels.has(label)),
      [],
    );
    assert.ok(changes.length > 0 && changes.every((change) => change === "POST /api/history/depots/refresh"));
    // The server has the last word, for example right after a role was changed.
    await press(de.header.refresh);
    assert.match(document.body.textContent ?? "", new RegExp(de.errors.read_only));
  });
});
