import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";

import type { AdminOpenBao, AdminSettings, AdminUser } from "./api";
import { SettingsPage } from "./components/SettingsPage";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { installTestDom } from "./installTestDom";
import { ThemeProvider } from "./theme";

async function renderClient(node: ReturnType<typeof createElement>) {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
  });
  return { host, root };
}

const users: AdminUser[] = [
  {
    id: "user-admin",
    username: "admin",
    displayName: "Administrator",
    role: "admin",
    authMode: "local",
    oidcSubject: null,
    oidcEmail: null,
    isActive: true,
    isBreakGlass: true,
  },
];

const openbao: AdminOpenBao = {
  enabled: false,
  address: "",
  mount: "secret",
  secretPath: "kinworth/vault-key",
  authMode: "approle",
  roleId: null,
  hasSecret: false,
  autoUnlockedOnBoot: false,
  status: "unconfigured",
  statusMessage: "OpenBao is not configured",
};

const settings: AdminSettings = {
  oidcEnabled: false,
  oidcProviderName: "SSO",
  refreshIntervalHours: 24,
  snapshotEnabled: true,
  snapshotTime: "22:30",
  snapshotTz: "Europe/Zurich",
  oidcConfigured: true,
  issuerUrl: "https://idp.example.com",
  clientId: "kinworth",
  oidcAdminGroups: ["kinworth-admins"],
  oidcMemberGroups: ["kinworth-users"],
  oidcGroupMapping: true,
};

describe("settings interactions", () => {
  it("opens the create-user form and reveals password fields for local login", async () => {
    const { host } = await renderClient(
      createElement(SettingsPage, {
        vaultUnlocked: true,
        initialUsers: users,
        initialSettings: settings,
        initialOpenBao: openbao,
      }),
    );
    const add = [...host.querySelectorAll("button")].find((button) => button.textContent === de.settings.addUser);
    assert.ok(add);
    await act(async () => {
      add.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.match(host.textContent ?? "", /Benutzer anlegen/);
    assert.ok(host.querySelector("#new-username"));
    assert.ok(host.querySelector("#new-password"));

    const auth = host.querySelector("#new-auth") as HTMLSelectElement | null;
    assert.ok(auth);
    await act(async () => {
      auth.value = "oidc";
      auth.dispatchEvent(new window.Event("change", { bubbles: true }));
    });
    assert.equal(host.querySelector("#new-password"), null);
    assert.ok(host.querySelector("#new-subject"));
  });

  it("switches the sidebar to automation and vault sections", async () => {
    const { host } = await renderClient(
      createElement(SettingsPage, {
        vaultUnlocked: true,
        initialUsers: users,
        initialSettings: settings,
        initialOpenBao: openbao,
      }),
    );
    const automation = [...host.querySelectorAll("button")].find((button) => button.textContent === de.settings.automation);
    assert.ok(automation);
    await act(async () => {
      automation.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.match(host.textContent ?? "", /Kurs-Aktualisierung \(Stunden\)/);
    const timezone = host.querySelector("#snapshot-tz") as HTMLInputElement | null;
    assert.ok(timezone);
    assert.equal(timezone.value, "Europe/Zurich");

    const vault = [...host.querySelectorAll("button")].find((button) => button.textContent === de.settings.vault);
    assert.ok(vault);
    await act(async () => {
      vault.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.match(host.textContent ?? "", new RegExp(de.settings.downloadBackup));
    assert.match(host.textContent ?? "", new RegExp(de.settings.openbaoTitle));
    assert.match(host.textContent ?? "", new RegExp(de.settings.openbaoUnconfigured));
    assert.doesNotMatch(host.textContent ?? "", /Einstellungen gespeichert/);

    const sso = [...host.querySelectorAll("button")].find((button) => button.textContent === de.settings.sso);
    assert.ok(sso);
    await act(async () => {
      sso.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.match(host.textContent ?? "", new RegExp(de.settings.adminGroups));
    assert.match(host.textContent ?? "", /kinworth-admins/);
    assert.match(host.textContent ?? "", /kinworth-users/);
    assert.match(host.textContent ?? "", new RegExp(de.settings.accessModeGroups));
  });

  it("toggles AppRole and token fields and runs OpenBao actions", async () => {
    const calls: Array<{ url: string; method: string; body: string | null }> = [];
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      const method = init?.method ?? "GET";
      calls.push({ url, method, body: typeof init?.body === "string" ? init.body : null });
      if (url === "/api/admin/openbao/test") {
        return jsonResponse({ ok: true, sealed: false, initialized: true, message: "ok" });
      }
      if (url === "/api/admin/openbao/enable") {
        return jsonResponse({
          ...openbao,
          enabled: true,
          address: "http://openbao:8200",
          roleId: "role-1",
          hasSecret: true,
          status: "connected",
        });
      }
      if (url === "/api/admin/openbao/disable") {
        return jsonResponse({ ...openbao, enabled: false, status: "unconfigured" });
      }
      return jsonResponse(openbao);
    }) as typeof fetch;

    let originalConfirm: typeof window.confirm | undefined;
    try {
      const { host } = await renderClient(
        createElement(SettingsPage, {
          vaultUnlocked: true,
          initialUsers: users,
          initialSettings: settings,
          initialOpenBao: openbao,
        }),
      );
      originalConfirm = window.confirm;
      Object.defineProperty(window, "confirm", {
        configurable: true,
        writable: true,
        value: () => true,
      });
      const vault = [...host.querySelectorAll("button")].find((button) => button.textContent === de.settings.vault);
      assert.ok(vault);
      await act(async () => {
        vault.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });
      assert.ok(host.querySelector("#openbao-role"));
      assert.ok(host.querySelector("#openbao-secret"));
      assert.equal(host.querySelector("#openbao-token"), null);

      const tokenMode = [...host.querySelectorAll("button")].find(
        (button) => button.textContent === de.settings.openbaoTokenMode,
      );
      assert.ok(tokenMode);
      await act(async () => {
        tokenMode.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });
      assert.equal(host.querySelector("#openbao-role"), null);
      assert.ok(host.querySelector("#openbao-token"));

      const approle = [...host.querySelectorAll("button")].find(
        (button) => button.textContent === de.settings.openbaoApprole,
      );
      assert.ok(approle);
      await act(async () => {
        approle.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });

      const address = host.querySelector("#openbao-address") as HTMLInputElement | null;
      assert.ok(address);
      await act(async () => {
        address.value = "http://openbao:8200";
        address.dispatchEvent(new window.Event("input", { bubbles: true }));
      });

      const testButton = [...host.querySelectorAll("button")].find(
        (button) => button.textContent === de.settings.openbaoTest,
      );
      assert.ok(testButton);
      await act(async () => {
        testButton.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });
      await act(async () => {
        await Promise.resolve();
      });
      assert.match(host.textContent ?? "", new RegExp(de.settings.openbaoTestOk));

      const enable = [...host.querySelectorAll("button")].find(
        (button) => button.textContent === de.settings.vaultSwitchToKms,
      );
      assert.ok(enable);
      await act(async () => {
        enable.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });
      await act(async () => {
        await Promise.resolve();
      });
      assert.match(host.textContent ?? "", new RegExp(de.settings.openbaoEnabled));
      const secret = host.querySelector("#openbao-secret") as HTMLInputElement | null;
      assert.ok(secret);
      assert.equal(secret.placeholder, de.settings.openbaoSecretKept);

      const disable = [...host.querySelectorAll("button")].find(
        (button) => button.textContent === de.settings.vaultSwitchToLocal,
      );
      assert.ok(disable);
      await act(async () => {
        disable.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });
      const password = host.querySelector("#local-vault-password") as HTMLInputElement | null;
      const confirm = host.querySelector("#local-vault-password-confirm") as HTMLInputElement | null;
      assert.ok(password);
      assert.ok(confirm);
      await act(async () => {
        password.value = "household-secret";
        password.dispatchEvent(new window.Event("input", { bubbles: true }));
        confirm.value = "household-secret";
        confirm.dispatchEvent(new window.Event("input", { bubbles: true }));
      });
      const submit = [...host.querySelectorAll("button")].find(
        (button) => button.textContent === de.settings.vaultSwitchConfirm,
      );
      assert.ok(submit);
      await act(async () => {
        submit.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });
      await act(async () => {
        await Promise.resolve();
      });
      assert.ok(calls.some((call) => call.url === "/api/admin/openbao/test" && call.method === "POST"));
      assert.ok(calls.some((call) => call.url === "/api/admin/openbao/enable" && call.method === "POST"));
      assert.ok(calls.some((call) => call.url === "/api/admin/openbao/disable" && call.method === "POST"));
    } finally {
      globalThis.fetch = originalFetch;
      if (originalConfirm) {
        Object.defineProperty(window, "confirm", {
          configurable: true,
          writable: true,
          value: originalConfirm,
        });
      }
    }
  });
});

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}
