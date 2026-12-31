import { closeApp, failure, fill, findButton, openApp, press, settle, submit, type TestRequest } from "./testApp";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { act } from "react";

import type { LedgerClient } from "./api";
import { de } from "./i18n/de";
import { FREE_ASSETS_ACCOUNT } from "./types";

const preview = {
  accountName: "Depot",
  brokerProfile: "Template",
  dateFrom: "2024-01-01",
  dateTo: "2024-02-01",
  newRows: 2,
  duplicateRows: 0,
  skippedRows: 0,
  securities: [],
  warnings: [],
  sampleNewRows: [],
  accountWouldBeCreated: false,
};

const imported = { parsed: 2, inserted: 2, duplicatesSkipped: 0, sourceName: "export.csv", skippedRows: [] };

function selected(): string | undefined {
  return document.querySelector<HTMLSelectElement>("#import-account")?.value;
}

async function chooseFile(name: string) {
  const input = document.querySelector<HTMLInputElement>("input[type=file]");
  assert.ok(input);
  Object.defineProperty(input, "files", { value: [new File(["a;b"], name)], configurable: true });
  await act(async () => {
    input.dispatchEvent(new window.Event("change", { bubbles: true }));
  });
  await settle();
}

async function createDepot(name: string) {
  await press(de.import.newAccount);
  const field = document.querySelector<HTMLInputElement>(`input[placeholder="${de.import.name}"]`);
  await fill(field, name);
  await submit(field?.form);
}

describe("the import of a depot statement", () => {
  afterEach(closeApp);

  async function openImport(answer: (request: TestRequest, demo: LedgerClient) => unknown = () => undefined) {
    const requests = await openApp((request, demo) => {
      const given = answer(request, demo);
      if (given !== undefined) {
        return given;
      }
      switch (`${request.method} ${request.path}`) {
        case "POST /api/accounts":
          return demo.createAccount(request.body);
        case "POST /api/import/preview":
          return { ...preview, accountName: request.body.accountKey };
        case "POST /api/import/csv":
          return imported;
        default:
          return undefined;
      }
    });
    await press(de.wealthHome.updateCapture);
    await press(de.wealthHome.actionImport);
    return requests;
  }

  const sentTo = (requests: TestRequest[], path: string) =>
    requests.filter((request) => request.path === path).map((request) => request.body.accountKey);

  it("goes to the depot that was just created", async () => {
    const requests = await openImport();
    await chooseFile("export.csv");
    assert.equal(selected(), FREE_ASSETS_ACCOUNT);
    await createDepot("Second depot");
    const created = selected();
    assert.notEqual(created, FREE_ASSETS_ACCOUNT);
    assert.deepEqual(sentTo(requests, "/api/import/preview"), [FREE_ASSETS_ACCOUNT, created]);
    await press(de.import.confirm);
    assert.deepEqual(sentTo(requests, "/api/import/csv"), [created]);
  });

  it("shows no preview of another depot after a quick change", async () => {
    let answerFirst: () => void = () => undefined;
    await openImport((request) =>
      request.path === "/api/import/preview" && request.body.accountKey === FREE_ASSETS_ACCOUNT
        ? new Promise((resolve) => {
            answerFirst = () => resolve({ ...preview, brokerProfile: "outdated" });
          })
        : undefined,
    );
    await chooseFile("export.csv");
    await createDepot("Second depot");
    await act(async () => answerFirst());
    await settle();
    assert.ok(findButton(de.import.confirm));
    assert.ok(!document.body.textContent?.includes("outdated"));
  });

  /** The new depot is stored, but the page does not know it before the next reload. */
  function assertNothingCanBeSent(requests: TestRequest[]) {
    assert.equal(selected(), FREE_ASSETS_ACCOUNT);
    assert.equal(findButton(de.import.confirm)?.disabled, true);
    findButton(de.import.confirm)?.click();
    assert.ok(document.querySelector<HTMLSelectElement>("#import-account")?.disabled);
    assert.ok(document.querySelector<HTMLInputElement>("input[type=file]")?.disabled);
    assert.ok(document.body.textContent?.includes(de.import.awaitingAccount));
    assert.deepEqual(sentTo(requests, "/api/import/csv"), []);
  }

  it("waits for a slow reload before it goes to the new depot", async () => {
    let slow = false;
    let answerReload: () => void = () => undefined;
    const requests = await openImport((request, demo) =>
      slow && request.path === "/api/history/wealth"
        ? new Promise((resolve) => {
            answerReload = () => resolve(demo.listWealthHistory(null));
          })
        : undefined,
    );
    await chooseFile("export.csv");
    slow = true;
    await createDepot("Second depot");
    assertNothingCanBeSent(requests);
    // A second depot at the same time would leave open which one is meant.
    await createDepot("Third depot");
    assert.equal(requests.filter((request) => request.path === "/api/accounts").length, 1);

    await act(async () => answerReload());
    await settle();
    assert.equal(selected(), "Second depot");
    await press(de.import.confirm);
    assert.deepEqual(sentTo(requests, "/api/import/csv"), ["Second depot"]);
  });

  /** Create a depot while the server can store it but answers nothing after that. */
  async function createWithoutReload() {
    const server = { reachable: true };
    const requests = await openImport((request) => {
      if (request.path === "/api/accounts") {
        server.reachable = false;
        return undefined;
      }
      return server.reachable || request.path !== "/api/portfolio" ? undefined : failure("database", 500);
    });
    await chooseFile("export.csv");
    await createDepot("Second depot");
    assert.ok(document.body.textContent?.includes(de.common.outdated));
    assertNothingCanBeSent(requests);
    return { requests, server };
  }

  it("selects the new depot with the next reload when the first one failed", async () => {
    const { requests, server } = await createWithoutReload();
    server.reachable = true;
    await press(de.common.retry);
    assert.equal(selected(), "Second depot");
    assert.ok(!document.body.textContent?.includes(de.import.awaitingAccount));
    await press(de.import.confirm);
    assert.deepEqual(sentTo(requests, "/api/import/csv"), ["Second depot"]);
  });

  it("can be used again after it was closed, even when no reload comes", async () => {
    const { requests } = await createWithoutReload();
    await press(de.drawer.close);
    await press(de.wealthHome.updateCapture);
    await press(de.wealthHome.actionImport);
    assert.equal(findButton(de.import.confirm), undefined);
    assert.equal(selected(), FREE_ASSETS_ACCOUNT);
    await chooseFile("other.csv");
    await press(de.import.confirm);
    assert.deepEqual(sentTo(requests, "/api/import/csv"), [FREE_ASSETS_ACCOUNT]);
  });

  it("stays with the depot before when the new one is refused", async () => {
    const requests = await openImport((request) =>
      request.path === "/api/accounts" ? failure("invalid_account") : undefined,
    );
    await chooseFile("export.csv");
    await createDepot("Second depot");
    assert.equal(selected(), FREE_ASSETS_ACCOUNT);
    await press(de.import.confirm);
    assert.deepEqual(sentTo(requests, "/api/import/csv"), [FREE_ASSETS_ACCOUNT]);
  });

  it("keeps the depot that somebody opened the import for while a new one was created", async () => {
    let answerCreate: () => void = () => undefined;
    await openImport((request, demo) =>
      request.path === "/api/accounts"
        ? new Promise((resolve) => {
            answerCreate = () => resolve(demo.createAccount(request.body));
          })
        : undefined,
    );
    await createDepot("Second depot");
    await press(de.drawer.close);
    await press(de.header.profile);
    await press(de.header.manage);
    await press(de.manageHub.accounts);
    const importButtons = [...document.querySelectorAll("button")].filter((item) => item.textContent === de.hub.importCsv);
    await act(async () => importButtons.at(-1)?.click());
    await settle();
    const wanted = selected();
    assert.notEqual(wanted, FREE_ASSETS_ACCOUNT);
    await act(async () => answerCreate());
    await settle();
    assert.equal(selected(), wanted);
    assert.equal(document.querySelector<HTMLSelectElement>("#import-account")?.disabled, false);
  });
});
