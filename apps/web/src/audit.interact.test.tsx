import "./installTestDom";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";

import type { AuditEntry } from "./api";
import { AuditPanel } from "./components/AuditPanel";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { formatDateTime } from "./i18n/format";
import { installTestDom } from "./installTestDom";

const originalFetch = globalThis.fetch;

/** Answer requests in their order and note their addresses. */
function answerWith(...bodies: Array<[status: number, body: unknown]>): string[] {
  const urls: string[] = [];
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    urls.push(String(input));
    const [status, body] = bodies[urls.length - 1];
    return new Response(JSON.stringify(body), { status });
  }) as typeof fetch;
  return urls;
}

async function renderPanel(): Promise<HTMLElement> {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  await act(async () => {
    createRoot(host).render(createElement(I18nProvider, { initial: "de" }, createElement(AuditPanel)));
  });
  return host;
}

function entry(id: number, values: Partial<AuditEntry>): AuditEntry {
  return {
    id,
    at: "2026-03-01T12:00:00Z",
    actorId: "user-1",
    actor: "person-a",
    action: "sign_in",
    outcome: "success",
    target: null,
    client: null,
    forwardedFor: null,
    detail: null,
    ...values,
  };
}

describe("audit log", () => {
  afterEach(() => {
    globalThis.fetch = originalFetch;
  });

  it("names actions and people, and loads older entries", async () => {
    const urls = answerWith(
      [
        200,
        {
          entries: [
            entry(9, { action: "user_changed", target: "person-b", detail: "role=member->admin" }),
            entry(8, { actorId: null, actor: "unknown", outcome: "failure", client: "192.0.2.1" }),
            entry(7, { actorId: null, actor: null, action: "ledger_unlocked" }),
          ],
          nextBefore: 7,
        },
      ],
      [
        200,
        {
          entries: [entry(6, { action: "from_a_newer_version", client: "192.0.2.1", forwardedFor: "203.0.113.9" })],
          nextBefore: null,
        },
      ],
    );
    const host = await renderPanel();
    let rows = [...host.querySelectorAll("li")].map((row) => row.textContent ?? "");
    assert.equal(rows.length, 3);
    assert.ok(rows[0].includes(de.audit.userChanged));
    assert.ok(rows[0].includes("person-a → person-b"));
    assert.ok(rows[0].includes("role=member->admin"));
    assert.ok(rows[0].includes(formatDateTime("de", "2026-03-01T12:00:00Z")));
    assert.ok(!rows[0].includes(de.audit.failure));
    assert.ok(rows[1].includes(`${de.audit.signIn}${de.audit.failure}`));
    assert.ok(rows[1].includes(`${de.audit.unknown} von 192.0.2.1`));
    assert.ok(rows[2].includes(de.audit.server));

    const more = host.querySelector("button");
    assert.equal(more?.textContent, de.audit.more);
    await act(async () => {
      more?.click();
    });
    assert.deepEqual(urls, ["/api/admin/audit", "/api/admin/audit?before=7"]);
    rows = [...host.querySelectorAll("li")].map((row) => row.textContent ?? "");
    assert.equal(rows.length, 4);
    assert.ok(rows[3].includes("from_a_newer_version"));
    assert.ok(rows[3].includes("von 203.0.113.9, gemeldet von 192.0.2.1"));
    assert.equal(host.querySelector("button"), null);
  });

  it("keeps the entries and the button when older ones do not load", async () => {
    answerWith(
      [200, { entries: [entry(2, {})], nextBefore: 2 }],
      [500, { code: "database", detail: "raw server text" }],
    );
    const host = await renderPanel();
    await act(async () => {
      host.querySelector("button")?.click();
    });
    assert.equal(host.querySelector("[role=alert]")?.textContent, de.audit.failed);
    assert.equal(host.querySelectorAll("li").length, 1);
    assert.equal(host.querySelector("button")?.disabled, false);
    assert.doesNotMatch(host.textContent ?? "", /raw server text/);
  });

  it("says so when there is nothing yet", async () => {
    answerWith([200, { entries: [], nextBefore: null }]);
    const host = await renderPanel();
    assert.ok(host.textContent?.includes(de.audit.empty));
  });

  it("has a name for every action of the server", () => {
    const read = (path: string) => readFileSync(join(import.meta.dirname, path), "utf8");
    const codes = [...read("../../../crates/kinworth-core/src/audit.rs").matchAll(/Self::\w+ => "(\w+)"/g)]
      .map((match) => match[1])
      .filter((code) => code !== "success" && code !== "failure");
    assert.ok(codes.length > 20);
    const panel = read("components/AuditPanel.tsx");
    assert.deepEqual(
      codes.filter((code) => !panel.includes(`  ${code}: "audit.`)),
      [],
    );
  });
});
