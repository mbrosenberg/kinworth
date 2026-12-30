import "./installTestDom";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";

import type { AdminNotifications } from "./api";
import { NotificationPanel } from "./components/NotificationPanel";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { installTestDom } from "./installTestDom";

const TOPIC = "https://ntfy.example.com/kinworth";

const stored: AdminNotifications = { enabled: true, kind: "ntfy", address: TOPIC, hasToken: true, failing: false };

const originalFetch = globalThis.fetch;
const calls: { call: string; body: unknown }[] = [];

/** Render the panel. The server gives one answer after the other. */
async function renderPanel(...answers: [unknown, number?][]) {
  installTestDom();
  calls.length = 0;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    calls.push({
      call: `${init?.method ?? "GET"} ${String(input)}`,
      body: init?.body ? JSON.parse(String(init.body)) : null,
    });
    const [body, status = 200] = answers[calls.length - 1];
    return new Response(JSON.stringify(body), { status });
  }) as typeof fetch;
  const host = document.createElement("div");
  document.body.appendChild(host);
  await act(async () => {
    createRoot(host).render(createElement(I18nProvider, { initial: "de" }, createElement(NotificationPanel)));
    await settle();
  });
  return host;
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

async function click(target: Element | null | undefined) {
  assert.ok(target);
  await act(async () => {
    target.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
    await settle();
  });
}

const button = (host: HTMLElement, label: string) =>
  [...host.querySelectorAll("button")].find((candidate) => candidate.textContent === label);

async function type(host: HTMLElement, selector: string, value: string) {
  const input = host.querySelector(selector) as HTMLInputElement;
  const setValue = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")?.set;
  await act(async () => {
    setValue?.call(input, value);
    input.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
}

describe("notification settings", () => {
  afterEach(() => {
    globalThis.fetch = originalFetch;
  });

  it("tests and saves a new receiver", async () => {
    const host = await renderPanel(
      [{ enabled: false, kind: "ntfy", address: "", hasToken: false, failing: false }],
      [{ ok: false, status: "rejected", httpStatus: 403 }],
      [stored],
    );
    await type(host, "#notification-address", TOPIC);
    await click(button(host, de.notifications.test));
    assert.match(host.querySelector("[role=alert]")?.textContent ?? "", /HTTP 403/);
    await type(host, "#notification-token", "tk_example");
    await click(button(host, de.settings.save));
    assert.ok(host.textContent?.includes(de.settings.saved));
    const token = host.querySelector("#notification-token") as HTMLInputElement;
    assert.equal(token.value, "");
    assert.equal(token.placeholder, de.settings.openbaoSecretKept);
    const receiver = { enabled: true, kind: "ntfy", address: TOPIC };
    assert.deepEqual(calls.slice(1), [
      { call: "POST /api/admin/notifications/test", body: receiver },
      { call: "PUT /api/admin/notifications", body: { ...receiver, token: "tk_example" } },
    ]);
  });

  it("drops the warning after a successful test and keeps what was entered", async () => {
    const host = await renderPanel(
      [{ ...stored, failing: true }],
      [{ ok: false, status: "unreachable" }],
      [{ ok: true, status: "sent" }],
      [stored],
    );
    await type(host, "#notification-token", "tk_new");
    await click(button(host, de.notifications.test));
    assert.ok(host.textContent?.includes(de.notifications.failing));
    await click(button(host, de.notifications.test));
    assert.ok(host.textContent?.includes(de.notifications.testSent));
    assert.equal(host.textContent?.includes(de.notifications.failing), false);
    assert.equal((host.querySelector("#notification-token") as HTMLInputElement).value, "tk_new");
    assert.equal(calls.length, 4);
  });

  it("explains a refused address and removes the token on request", async () => {
    const host = await renderPanel(
      [{ ...stored, failing: true }],
      [{ code: "notification_token_missing", detail: "raw server text" }, 400],
      [{ ...stored, hasToken: false }],
    );
    assert.equal(host.querySelector("[role=alert]")?.textContent, de.notifications.failing);
    await click(button(host, de.settings.save));
    assert.ok(host.textContent?.includes(de.notifications.tokenMissing));
    assert.doesNotMatch(host.textContent ?? "", /raw server text/);
    const remove = [...host.querySelectorAll("label")].find((label) => label.textContent === de.notifications.removeToken);
    await click(remove?.querySelector("input"));
    await click(button(host, de.settings.save));
    assert.deepEqual(calls[2].body, { enabled: true, kind: "ntfy", address: TOPIC, token: "" });
    assert.equal(host.textContent?.includes(de.notifications.removeToken), false);
  });
});
