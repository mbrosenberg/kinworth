import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App";
import { LoginCard } from "./components/LoginCard";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { installTestDom } from "./installTestDom";
import { resetConsumedOidcError } from "./oidcError";
import { ThemeProvider } from "./theme";

async function renderClient(node: ReturnType<typeof createElement>) {
  installTestDom();
  Object.defineProperty(globalThis, "localStorage", {
    value: window.localStorage,
    configurable: true,
  });
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
  });
  return { host, root };
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

describe("OIDC login card", () => {
  it("starts SSO with POST and then navigates to the authorization URL", async () => {
    const calls: Array<{ url: string; method: string; credentials: string | undefined }> = [];
    const assigned: string[] = [];
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      calls.push({
        url: String(input),
        method: init?.method ?? "GET",
        credentials: init?.credentials,
      });
      return jsonResponse({ authorizationUrl: "https://idp.example/authorize?client_id=kinworth" });
    }) as typeof fetch;

    try {
      const { host } = await renderClient(
        createElement(LoginCard, {
          pending: false,
          error: null,
          oidcEnabled: true,
          oidcProviderName: "Example IdP",
          vaultUnlocked: true,
          onSubmit: () => undefined,
          onForgot: () => undefined,
          navigate: (url) => {
            assigned.push(url);
          },
        }),
      );
      const button = [...host.querySelectorAll("button")].find((item) =>
        item.textContent?.includes("Example IdP"),
      );
      assert.ok(button);
      await act(async () => {
        button.click();
        button.click();
      });
      await act(async () => {
        await Promise.resolve();
      });
      assert.equal(calls.length, 1);
      assert.equal(calls[0]?.url, "/api/auth/oidc/start");
      assert.equal(calls[0]?.method, "POST");
      assert.equal(calls[0]?.credentials, "same-origin");
      assert.deepEqual(assigned, ["https://idp.example/authorize?client_id=kinworth"]);
      assert.equal(button.disabled, true);
    } finally {
      globalThis.fetch = originalFetch;
    }
  });

  it("shows a German error when the SSO start request fails", async () => {
    const { host } = await renderClient(
      createElement(LoginCard, {
        pending: false,
        error: null,
        oidcEnabled: true,
        oidcProviderName: "Example IdP",
        vaultUnlocked: true,
        onSubmit: () => undefined,
        onForgot: () => undefined,
      }),
    );
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async () =>
      jsonResponse({ code: "vault_locked", detail: "the vault is locked" }, 423)) as typeof fetch;
    try {
      const button = [...host.querySelectorAll("button")].find((item) =>
        item.textContent?.includes("Example IdP"),
      );
      assert.ok(button);
      await act(async () => {
        button.click();
      });
      await act(async () => {
        await Promise.resolve();
      });
      const alert = host.querySelector("[role='alert']");
      assert.equal(alert?.textContent, de.auth.oidcVaultLocked);
      assert.equal(button.disabled, false);
    } finally {
      globalThis.fetch = originalFetch;
    }
  });
});

describe("OIDC callback errors", () => {
  it("surfaces oidc_error on the login card after the initial mount", async () => {
    resetConsumedOidcError();
    installTestDom();
    Object.defineProperty(globalThis, "localStorage", {
      value: window.localStorage,
      configurable: true,
    });
    window.history.replaceState({}, "", "/?oidc_error=unauthorized");
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url === "/api/health") {
        return jsonResponse({
          ok: true,
          state: "unlocked",
          authenticated: false,
          hasExistingData: true,
          authRequired: true,
          oidcEnabled: true,
          oidcProviderName: "Example IdP",
        });
      }
      return jsonResponse({ code: "unauthorized", detail: "authentication required" }, 401);
    }) as typeof fetch;

    const host = document.createElement("div");
    document.body.appendChild(host);
    const root = createRoot(host);
    try {
      await act(async () => {
        root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, createElement(App))));
      });
      for (let attempt = 0; attempt < 30; attempt += 1) {
        if (host.querySelector("[role='alert']")) {
          break;
        }
        await act(async () => {
          await new Promise((resolve) => setTimeout(resolve, 10));
        });
      }
      const alert = host.querySelector("[role='alert']");
      assert.equal(alert?.textContent, de.auth.oidcUnauthorized);
      assert.equal(window.location.search.includes("oidc_error"), false);
    } finally {
      globalThis.fetch = originalFetch;
      resetConsumedOidcError();
    }
  });
});

describe("a session that ends", () => {
  it("asks for a new sign-in when the server no longer knows the session", async () => {
    const originalFetch = globalThis.fetch;
    let healthChecks = 0;
    globalThis.fetch = (async (input: RequestInfo | URL) => {
      if (String(input) !== "/api/health") {
        return jsonResponse({ code: "unauthorized", detail: "authentication required" }, 401);
      }
      healthChecks += 1;
      return jsonResponse({
        ok: true,
        state: "unlocked",
        authenticated: healthChecks === 1,
        hasExistingData: true,
        authRequired: true,
      });
    }) as typeof fetch;
    try {
      const { host } = await renderClient(createElement(App));
      for (let attempt = 0; attempt < 30 && !host.querySelector("input[type='password']"); attempt += 1) {
        await act(async () => {
          await new Promise((resolve) => setTimeout(resolve, 10));
        });
      }
      assert.ok(host.querySelector("input[type='password']"));
      assert.equal(host.querySelector("[role='alert']")?.textContent, de.auth.sessionEnded);
    } finally {
      globalThis.fetch = originalFetch;
    }
  });
});
