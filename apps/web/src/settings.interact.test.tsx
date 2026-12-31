import { renderClient } from "./testRender";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { act, createElement } from "react";

import type { AdminOpenBao, AdminSettings, AdminUser } from "./api";
import { SettingsPage } from "./components/SettingsPage";
import { de } from "./i18n/de";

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
  vaultKeyMode: "local_password",
};

const settings: AdminSettings = {
  oidcEnabled: false,
  oidcProviderName: "SSO",
  refreshIntervalHours: 24,
  snapshotEnabled: true,
  snapshotTime: "22:30",
  snapshotTz: "Europe/Zurich",
  oidcConfigured: true,
  oidcSource: "environment",
  oidcCallbackUrl: "https://kinworth.example.com/api/auth/oidc/callback",
  internalIssuerUrl: null,
  oidcAllowedEmails: [],
  issuerUrl: "https://idp.example.com",
  clientId: "kinworth",
  oidcAdminGroups: ["kinworth-admins"],
  oidcMemberGroups: ["kinworth-users"],
  oidcViewerGroups: [],
  oidcGroupMapping: true,
};

describe("settings interactions", () => {
  it("opens the create-user form and reveals password fields for local login", async () => {
    const { host } = await renderClient(
      createElement(SettingsPage, {
        vaultUnlocked: true,
        onKeySwitched: () => undefined,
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
    assert.equal(host.querySelector("#new-subject"), null);

    // Groups decide here, so the username alone links the account.
    const save = [...host.querySelectorAll("button")].find((button) => button.textContent === de.settings.save);
    assert.ok(save);
    await type(host, "#new-username", "person.a");
    await type(host, "#new-display", "Person A");
    assert.equal(save.disabled, false);
    assert.match(host.textContent ?? "", new RegExp(de.settings.ssoLinkByUsername));
    await act(async () => {
      auth.value = "both";
      auth.dispatchEvent(new window.Event("change", { bubbles: true }));
    });
    await type(host, "#new-password", "member-secret-1");
    assert.equal(save.disabled, true);
    await type(host, "#new-email", "person@example.com");
    assert.equal(save.disabled, false);
  });

  it("sets up single sign-on, explains errors, and tests the provider", async () => {
    const calls: Array<{ url: string; method: string; body: Record<string, unknown> }> = [];
    const answers: Array<() => Response> = [
      () => jsonResponse({ code: "oidc_access_missing", detail: "raw server text" }, 400),
      () => jsonResponse({ ok: false, status: "credentials_rejected" }),
      () =>
        jsonResponse({
          ...settings,
          oidcEnabled: true,
          oidcSource: "settings",
          oidcAdminGroups: ["admins", "Print Admins"],
        }),
    ];
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
      calls.push({ url: String(input), method: init?.method ?? "GET", body: JSON.parse(String(init?.body)) });
      return answers[calls.length - 1]();
    }) as typeof fetch;
    try {
      const { host } = await renderClient(
        createElement(SettingsPage, {
          vaultUnlocked: true,
          onKeySwitched: () => undefined,
          initialUsers: users,
          initialSettings: {
            ...settings,
            oidcConfigured: false,
            oidcSource: null,
            issuerUrl: null,
            clientId: null,
            oidcAdminGroups: [],
            oidcMemberGroups: [],
            oidcViewerGroups: [],
            oidcGroupMapping: false,
          },
          initialOpenBao: openbao,
        }),
      );
      await click(host, de.settings.sso);
      assert.match(host.textContent ?? "", /https:\/\/kinworth\.example\.com\/api\/auth\/oidc\/callback/);
      await type(host, "#sso-issuer", "https://idp.example.com");
      await type(host, "#sso-client-id", "kinworth");
      await type(host, "#sso-client-secret", "client-secret");
      await click(host, de.settings.save);
      assert.match(host.textContent ?? "", new RegExp(de.settings.ssoAccessMissing));
      assert.doesNotMatch(host.textContent ?? "", /raw server text/);

      await type(host, "#sso-admin-groups", "admins, Print Admins,");
      await type(host, "#sso-member-groups", "family");
      await type(host, "#sso-viewer-groups", "guests");
      await click(host, de.settings.openbaoTest);
      assert.match(host.textContent ?? "", new RegExp(de.settings.ssoTestRejected));

      await click(host, de.settings.save);
      assert.match(host.textContent ?? "", new RegExp(de.settings.saved));
      assert.doesNotMatch(host.textContent ?? "", new RegExp(de.settings.ssoAccessMissing));
      const secret = host.querySelector("#sso-client-secret") as HTMLInputElement;
      assert.equal(secret.value, "");
      assert.equal(secret.placeholder, de.settings.openbaoSecretKept);
      assert.ok([...host.querySelectorAll("button")].some((button) => button.textContent === de.settings.ssoRemove));

      assert.deepEqual(
        calls.map((call) => `${call.method} ${call.url}`),
        ["PUT /api/admin/sso", "POST /api/admin/sso/test", "PUT /api/admin/sso"],
      );
      assert.deepEqual(calls[2].body, {
        enabled: true,
        providerName: "SSO",
        issuerUrl: "https://idp.example.com",
        internalIssuerUrl: "",
        clientId: "kinworth",
        clientSecret: "client-secret",
        adminGroups: ["admins", "Print Admins"],
        memberGroups: ["family"],
        viewerGroups: ["guests"],
        allowedEmails: [],
      });
    } finally {
      globalThis.fetch = originalFetch;
    }
  });

  it("switches the sidebar to automation and vault sections", async () => {
    const { host } = await renderClient(
      createElement(SettingsPage, {
        vaultUnlocked: true,
        onKeySwitched: () => undefined,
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
    // The environment wins, so there is nothing to type.
    assert.match(host.textContent ?? "", /KINWORTH_OIDC_/);
    assert.equal(host.querySelector("#sso-issuer"), null);
  });

  it("replaces the key of another server in OpenBao only after a second question", async () => {
    const sent: boolean[] = [];
    const originalFetch = globalThis.fetch;
    globalThis.fetch = (async (_input: RequestInfo | URL, init?: RequestInit) => {
      const { overwriteKey } = JSON.parse(String(init?.body)) as { overwriteKey: boolean };
      sent.push(overwriteKey);
      return overwriteKey
        ? jsonResponse({ ...openbao, enabled: true, status: "connected" })
        : jsonResponse({ code: "openbao_key_exists", detail: "raw server text" }, 409);
    }) as typeof fetch;
    const { host } = await renderClient(
      createElement(SettingsPage, {
        vaultUnlocked: true,
        initialUsers: users,
        initialSettings: settings,
        initialOpenBao: openbao,
        onKeySwitched: () => undefined,
      }),
    );
    const originalConfirm = window.confirm;
    let mayOverwrite = false;
    window.confirm = (question) => question !== de.settings.openbaoConfirmOverwrite || mayOverwrite;
    try {
      await click(host, de.settings.vault);
      await click(host, de.settings.vaultSwitchToKms);
      assert.deepEqual(sent, [false]);
      assert.match(host.textContent ?? "", new RegExp(de.errors.openbao_key_exists));
      assert.doesNotMatch(host.textContent ?? "", /raw server text/);

      mayOverwrite = true;
      await click(host, de.settings.vaultSwitchToKms);
      assert.deepEqual(sent, [false, false, true]);
      assert.match(host.textContent ?? "", new RegExp(de.settings.openbaoEnabled));
    } finally {
      globalThis.fetch = originalFetch;
      window.confirm = originalConfirm;
    }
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
          onKeySwitched: () => undefined,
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

async function type(host: HTMLElement, selector: string, value: string) {
  const input = host.querySelector(selector) as HTMLInputElement | null;
  assert.ok(input, selector);
  // React ignores a value that was set through its own tracked property.
  const setValue = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value")?.set;
  await act(async () => {
    setValue?.call(input, value);
    input.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
}

async function click(host: HTMLElement, label: string) {
  const button = [...host.querySelectorAll("button")].find((candidate) => candidate.textContent === label);
  assert.ok(button, label);
  await act(async () => {
    button.dispatchEvent(new window.MouseEvent("click", { bubbles: true, cancelable: true }));
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}
