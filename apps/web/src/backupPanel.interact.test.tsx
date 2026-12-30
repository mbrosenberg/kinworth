import "./installTestDom";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";

import type { AdminBackups } from "./api";
import { BackupPanel } from "./components/BackupPanel";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { formatDateTime, formatFileSize } from "./i18n/format";
import { installTestDom } from "./installTestDom";

const NAME = "kinworth-backup-20240601T001500Z.tar";

const view: AdminBackups = {
  enabled: true,
  time: "02:15",
  keep: 14,
  timezone: "Europe/Zurich",
  folder: "/data/backups",
  encrypted: true,
  lastResult: { ok: true, at: "2024-06-01T00:15:02Z", detail: null },
  overdue: false,
  backups: [{ name: NAME, at: "2024-06-01T00:15:00Z", size: 2_400_000 }],
};

const originalFetch = globalThis.fetch;
const calls: { method: string; body: unknown }[] = [];

/** Render the panel. The server gives one answer after the other. */
async function renderPanel(...answers: AdminBackups[]) {
  installTestDom();
  calls.length = 0;
  globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
    assert.equal(String(input), "/api/admin/backups");
    calls.push({ method: init?.method ?? "GET", body: init?.body ? JSON.parse(String(init.body)) : null });
    return new Response(JSON.stringify(answers[calls.length - 1]), { status: 200 });
  }) as typeof fetch;
  const host = document.createElement("div");
  document.body.appendChild(host);
  await act(async () => {
    createRoot(host).render(createElement(I18nProvider, { initial: "de" }, createElement(BackupPanel)));
    await settle();
  });
  return host;
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

async function click(host: HTMLElement, label: string) {
  const button = [...host.querySelectorAll("button")].find((candidate) => candidate.textContent === label);
  assert.ok(button, label);
  await act(async () => {
    button.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
    await settle();
  });
}

async function type(host: HTMLElement, selector: string, value: string) {
  const input = host.querySelector(selector) as HTMLInputElement;
  const setValue = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")?.set;
  await act(async () => {
    setValue?.call(input, value);
    input.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
}

const alerts = (host: HTMLElement) => [...host.querySelectorAll("[role=alert]")].map((node) => node.textContent).join(" ");

describe("backup settings", () => {
  afterEach(() => {
    globalThis.fetch = originalFetch;
  });

  it("lists the backups and saves the schedule", async () => {
    const host = await renderPanel(view, { ...view, keep: 7 });
    assert.equal(alerts(host), "");
    const text = host.textContent ?? "";
    assert.ok(text.includes(formatDateTime("de", "2024-06-01T00:15:00Z")), text);
    assert.match(text, /2\.4 MB/);
    assert.match(text, /\/data\/backups/);
    assert.match(text, /Europe\/Zurich/);
    assert.equal(host.querySelector("a")?.getAttribute("href"), `/api/admin/backups/${NAME}`);

    await type(host, "#backup-keep", "0");
    await click(host, de.settings.save);
    assert.equal(alerts(host), de.backups.invalidKeep);
    await type(host, "#backup-keep", "7");
    await click(host, de.settings.save);
    assert.ok(host.textContent?.includes(de.settings.saved));
    assert.deepEqual(calls.slice(1), [{ method: "PUT", body: { enabled: true, time: "02:15", keep: 7 } }]);
  });

  it("warns about a failed run and an old backup, and backs up on demand", async () => {
    const failed: AdminBackups = {
      ...view,
      lastResult: { ok: false, at: "2024-06-04T00:15:00Z", detail: "No space left on device" },
      overdue: true,
    };
    const host = await renderPanel(failed, view);
    assert.match(alerts(host), /No space left on device/);
    assert.ok(alerts(host).includes(de.backups.overdue));
    await click(host, de.backups.runNow);
    assert.deepEqual(calls[1], { method: "POST", body: null });
    assert.equal(alerts(host), "");
  });

  it("does not warn about old backups while the automatic ones are off", async () => {
    const host = await renderPanel({ ...view, enabled: false, overdue: true });
    assert.equal(alerts(host), "");
    const none = await renderPanel({ ...view, lastResult: null, backups: [] });
    assert.ok(none.textContent?.includes(de.backups.none));
  });

  it("does not call the backups of an unencrypted ledger encrypted", async () => {
    const intro = (text: string) => text.replace("{folder}", view.folder);
    const encrypted = await renderPanel(view);
    assert.ok(encrypted.textContent?.includes(intro(de.backups.intro)));
    const plaintext = await renderPanel({ ...view, encrypted: false });
    assert.ok(plaintext.textContent?.includes(intro(de.backups.introPlaintext)));
    assert.equal(plaintext.textContent?.includes(intro(de.backups.intro)), false);
  });
});

describe("file sizes", () => {
  it("uses the unit that reads best", () => {
    assert.equal(formatFileSize(0), "0 kB");
    assert.equal(formatFileSize(1_500), "2 kB");
    assert.equal(formatFileSize(1_000_000), "1.0 MB");
  });
});
