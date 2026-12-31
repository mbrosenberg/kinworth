import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { JSDOM } from "jsdom";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";

import { ExportPanel } from "./components/ExportPanel";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { createPreviewClient } from "./preview";

const originalFetch = globalThis.fetch;

describe("data export", () => {
  it("offers each file and says why a download failed", async () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    const { window } = new JSDOM("<!doctype html><html><body></body></html>", { url: "http://localhost/" });
    Object.defineProperty(globalThis, "window", { value: window, configurable: true });
    Object.defineProperty(globalThis, "document", { value: window.document, configurable: true });
    const saved: string[] = [];
    window.HTMLAnchorElement.prototype.click = function click(this: HTMLAnchorElement) {
      saved.push(this.download);
    };
    const requests: string[] = [];
    let locked = false;
    globalThis.fetch = (async (input: RequestInfo | URL) => {
      requests.push(String(input));
      return locked
        ? Response.json({ code: "locked", detail: "" }, { status: 423 })
        : new Response("date\n", {
            headers: { "Content-Disposition": 'attachment; filename="kinworth-cash-2026-01-31.csv"' },
          });
    }) as typeof fetch;

    const { accounts, familyMembers } = await createPreviewClient().loadDashboard(null);
    const depots = accounts.filter((account) => account.kind === "broker");
    const host = document.createElement("div");
    document.body.appendChild(host);
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(
          createElement(
            I18nProvider,
            { initial: "de" },
            createElement(ExportPanel, { accounts, members: familyMembers }),
          ),
        );
      });
      const buttons = [...host.querySelectorAll("button")];
      assert.equal(buttons.length, depots.length + 7);
      for (const button of buttons) {
        await act(async () => button.click());
      }
      assert.deepEqual(requests, [
        ...depots.map((depot) => `/api/export/transactions?accountKey=${encodeURIComponent(depot.key)}`),
        "/api/export/holdings",
        "/api/export/cash",
        "/api/export/net-worth",
        "/api/export/cash-flow",
        "/api/export/other-assets",
        "/api/export/planning",
        "/api/export/allocation",
      ]);
      assert.equal(saved.length, buttons.length);
      assert.equal(saved[0], "kinworth-cash-2026-01-31.csv");
      assert.equal(host.querySelector("[role=alert]"), null);

      locked = true;
      await act(async () => buttons[0].click());
      assert.equal(host.querySelector("[role=alert]")?.textContent, de.errors.locked);
      assert.equal(saved.length, buttons.length);
    } finally {
      await act(async () => root.unmount());
      globalThis.fetch = originalFetch;
    }
  });
});
