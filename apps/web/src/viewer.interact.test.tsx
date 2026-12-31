import { closeApp, demoAnswer, failure, fill, health, openApp, press, settle, TEST_USER } from "./testApp";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { act } from "react";

import { de } from "./i18n/de";
import type { Role } from "./roles";

describe("the read-only role", () => {
  afterEach(closeApp);

  /**
   * Open the app and return every request that is not a `GET`.
   * The username of a later sign-in is the role. `adjust` changes the data of the demo.
   */
  async function open(role: Role, adjust: (path: string, data: any) => unknown = (_, data) => data) {
    const changes: string[] = [];
    let signedIn: string | null = role;
    const currentHealth = () =>
      health({
        authenticated: signedIn !== null,
        user: signedIn && { ...TEST_USER, id: signedIn, username: signedIn, role: signedIn },
      });
    await openApp(async (request, demo) => {
      const { method, path, body } = request;
      if (path === "/api/auth/logout" || path === "/api/auth/login") {
        signedIn = path.endsWith("login") ? body.username : null;
        return currentHealth();
      }
      if (method !== "GET") {
        changes.push(`${method} ${path}`);
        return failure("read_only", 403);
      }
      if (path === "/api/health") {
        return currentHealth();
      }
      if (path === "/api/projection/horizon") {
        return { horizonYears: 6, persisted: true };
      }
      const data: any = await demoAnswer(demo, request);
      if (path === "/api/history/depots") {
        // Prices of earlier days are missing, so someone who may edit loads them at once.
        return adjust(path, { ...data, coverage: { ...data.coverage, historicalFetched: false } });
      }
      return adjust(path, data);
    });
    return { changes };
  }

  function buttons(): HTMLButtonElement[] {
    return [...document.querySelectorAll("button")];
  }

  /** Sign out from the profile menu, then in again as somebody else. */
  async function changeUser(role: Role) {
    await press(de.header.profile);
    await press(de.header.logout);
    for (const [id, text] of [
      ["home-username", role],
      ["home-password", "person-a-secret"],
    ]) {
      await fill(document.getElementById(id), text);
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
    await press(de.planning.tabCompound);
    const horizon = (years: number) => new RegExp(de.projection.wealthInYears.replace("{years}", String(years)));
    const page = () => document.body.textContent ?? "";
    assert.match(page(), horizon(6));
    await press("10");
    assert.match(page(), horizon(10));
    await press(de.view.cashflow);
    await press(de.view.planning);
    await press(de.planning.tabCompound);
    assert.match(page(), horizon(10));
    // The person filter starts the board anew.
    await press("Person A");
    assert.match(page(), horizon(10));
    assert.deepEqual(changes, []);
    // Someone who may edit plans with the horizon of the household.
    await changeUser("member");
    await press(de.view.planning);
    await press(de.planning.tabCompound);
    assert.match(page(), horizon(6));
  });

  it("offers no change before the server has said who is signed in", async () => {
    await openApp(() => new Promise(() => undefined));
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
