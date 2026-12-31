import { installTestDom } from "./installTestDom";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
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
  const { window } = installTestDom();
  Object.defineProperty(globalThis, "localStorage", { value: window.localStorage, configurable: true });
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

  /**
   * Open the app and return the page and every request that is not a `GET`.
   * The username of a later sign-in is the role. `adjust` changes the data of the demo.
   */
  async function open(role: Role, adjust: (path: string, data: any) => unknown = (_, data) => data) {
    installDom();
    const demo = createPreviewClient();
    const changes: string[] = [];
    let signedIn: string | null = role;
    const health = () => ({
      ok: true,
      state: "unlocked",
      authenticated: signedIn !== null,
      authRequired: true,
      vaultKeyMode: "local_password",
      user: signedIn && {
        id: signedIn,
        username: signedIn,
        displayName: "Person A",
        role: signedIn,
        authMode: "local",
        email: null,
      },
    });
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = new URL(String(input), "http://localhost");
      if (url.pathname === "/api/auth/logout" || url.pathname === "/api/auth/login") {
        signedIn = url.pathname.endsWith("login") ? JSON.parse(String(init?.body)).username : null;
        return Response.json(health());
      }
      if (init?.method && init.method !== "GET") {
        changes.push(`${init.method} ${url.pathname}`);
        return Response.json({ code: "read_only", detail: "" }, { status: 403 });
      }
      if (url.pathname === "/api/health") {
        return Response.json(health());
      }
      return Response.json(adjust(url.pathname, await answer(demo, url)));
    }) as typeof fetch;
    await render();
    return { changes };
  }

  async function render() {
    const host = document.createElement("div");
    document.body.appendChild(host);
    root = createRoot(host);
    await act(async () => {
      root?.render(
        createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, createElement(App))),
      );
    });
    await settle();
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

  /** Sign out from the profile menu, then in again as somebody else. */
  async function changeUser(role: Role) {
    await press(de.header.profile);
    await press(de.header.logout);
    for (const [id, text] of [
      ["home-username", role],
      ["home-password", "person-a-secret"],
    ]) {
      const input = document.getElementById(id) as HTMLInputElement;
      await act(async () => {
        Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")?.set?.call(input, text);
        input.dispatchEvent(new window.Event("input", { bubbles: true }));
      });
    }
    await press(de.auth.login);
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
    const horizon = (years: number) => new RegExp(de.projection.wealthInYears.replace("{years}", String(years)));
    const page = () => document.body.textContent ?? "";
    assert.match(page(), horizon(6));
    await press("10");
    assert.match(page(), horizon(10));
    await press(de.view.cashflow);
    await press(de.view.planning);
    assert.match(page(), horizon(10));
    // The person filter starts the board anew.
    await press("Person A");
    assert.match(page(), horizon(10));
    assert.deepEqual(changes, []);
    // Someone who may edit plans with the horizon of the household.
    await changeUser("member");
    await press(de.view.planning);
    assert.match(page(), horizon(6));
  });

  it("offers no change before the server has said who is signed in", async () => {
    installDom();
    globalThis.fetch = (() => new Promise(() => undefined)) as typeof fetch;
    await render();
    await press(de.header.profile);
    const labels = buttons().map((button) => button.textContent ?? "");
    assert.ok(!labels.some((label) => label.includes(de.header.refresh) || label.includes(de.header.manage)));
  });

  it("starts anew after another person has signed in", async () => {
    const { changes } = await open("admin");
    const opened: [string[], string][] = [
      [[de.header.profile, de.header.manage], de.manageHub.subtitle],
      [[de.wealthHome.updateCapture, de.wealthHome.actionManual], de.manageHub.manualsPageHint],
      [[de.wealthHome.updateCapture, de.wealthHome.actionImport], de.import.description],
      [[de.header.profile, de.header.manage, de.header.changePassword], de.auth.currentPassword],
    ];
    for (const [path, text] of opened) {
      for (const label of path) {
        await press(label);
      }
      assert.ok(document.body.textContent?.includes(text), text);
      await changeUser("viewer");
      assert.ok(!document.body.textContent?.includes(text), text);
      assert.ok(document.body.textContent?.includes(de.wealthHome.positionsTitle));
      await changeUser("admin");
      assert.ok(!document.body.textContent?.includes(text), text);
    }
    assert.deepEqual(changes, []);
  });

  /** A ledger with nothing in it but one position without a price. */
  function sparse(path: string, data: any): unknown {
    switch (path) {
      case "/api/portfolio":
        return { ...data, accounts: [], hasTransactions: false, unpricedOpenCount: 1 };
      case "/api/history":
        return [];
      case "/api/history/wealth":
        return { points: [], gaps: [] };
      case "/api/history/depots":
        return { ...data, points: [] };
      case "/api/positions/detail":
        return { ...data, missingPrice: true };
      default:
        return data;
    }
  }

  const advice = [
    de.holdings.unpricedFix,
    de.detail.missingPriceFix,
    de.hub.emptyBody,
    de.empty.body,
    de.history.emptyFix,
    de.timeline.emptyFix,
    de.depot.emptyFix,
  ];

  /** The advice that somebody reads in an empty ledger. */
  async function adviceFor(role: Role): Promise<string[]> {
    await open(role, sparse);
    let text = document.body.textContent ?? "";
    assert.ok(text.includes(de.holdings.unpricedOne.replace("{count}", "1")));
    assert.ok(text.includes(de.empty.title));
    await press(de.wealthHome.positionsTitle);
    const position = document.querySelector<HTMLButtonElement>("section button[aria-expanded=false]");
    assert.ok(position);
    await act(async () => position.click());
    await settle();
    text += document.body.textContent;
    assert.ok(text.includes(de.detail.missingPrice));
    await press(de.wealthHome.positionsBack);
    await press(de.wealthHome.historyTitle);
    await press(de.depot.seriesWealth);
    text += document.body.textContent;
    await press(de.depot.seriesDepots);
    text += document.body.textContent;
    assert.ok(text.includes(de.timeline.empty));
    assert.ok(text.includes(de.depot.empty));
    return advice.filter((sentence) => text.includes(sentence));
  }

  it("does not tell a viewer to add or change something", async () => {
    assert.deepEqual(await adviceFor("viewer"), []);
  });

  it("tells a member what to do in an empty ledger", async () => {
    assert.deepEqual(await adviceFor("member"), advice);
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
