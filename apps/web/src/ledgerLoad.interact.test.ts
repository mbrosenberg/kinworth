import { closeApp, failure, findButton, openApp, pageText, press, type TestRequest } from "./testApp";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";

import { de } from "./i18n/de";

describe("the first load with a remembered person", () => {
  afterEach(closeApp);

  const loads = (requests: TestRequest[]) =>
    requests.filter((request) => request.path === "/api/history/wealth").map((request) => request.query.get("ownerId"));

  it("asks for the history once", async () => {
    assert.deepEqual(loads(await openApp(undefined, "/?person=1")), ["1"]);
  });

  it("falls back to the household when the person is gone", async () => {
    const requests = await openApp(
      (request) => (request.query.get("ownerId") === "9" ? failure("unknown_member", 404) : undefined),
      "/?person=9",
    );
    assert.deepEqual(loads(requests), ["9", null]);
    assert.ok(findButton(de.wealthHome.positionsTitle));
    assert.equal(window.location.search, "");
  });

  it("does not ask twice after another error", async () => {
    const requests = await openApp(
      (request) => (request.path === "/api/history/wealth" ? failure("database", 500) : undefined),
      "/?person=1",
    );
    assert.deepEqual(loads(requests), ["1"]);
    assert.ok(pageText().includes(de.errors.database));
  });
});

describe("a change that is stored while the reload fails", () => {
  afterEach(closeApp);

  it("counts as done and can be taken back once", async () => {
    let reachable = true;
    const requests = await openApp((request) => {
      if (request.method === "DELETE" || request.method === "POST") {
        reachable = false;
        return new Response(null, { status: 204 });
      }
      return reachable ? undefined : failure("database", 500);
    });
    await press(de.wealthHome.positionsTitle);
    await press("Bitcoin");
    await press(de.detail.delete);
    assert.ok(pageText().includes(de.common.outdated));
    assert.ok(!pageText().includes(de.errors.database));

    await press(de.undo.action);
    assert.ok(pageText().includes(de.common.outdated));
    assert.equal(findButton(de.undo.action), undefined);
    assert.deepEqual(
      requests.filter((request) => request.method !== "GET").map((request) => `${request.method} ${request.path}`),
      ["DELETE /api/crypto/1", "POST /api/crypto"],
    );

    reachable = true;
    await press(de.common.retry);
    assert.ok(!pageText().includes(de.common.outdated));
  });
});
