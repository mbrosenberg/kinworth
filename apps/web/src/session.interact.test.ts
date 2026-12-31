import {
  closeApp,
  failure,
  fill,
  findButton,
  health,
  mountApp,
  openApp,
  pageText,
  press,
  submit,
  TEST_USER,
  type TestRequest,
} from "./testApp";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { act } from "react";

import { de } from "./i18n/de";

const openbao = {
  enabled: false,
  address: "https://openbao.example.com",
  mount: "secret",
  secretPath: "kinworth/vault-key",
  authMode: "approle",
  roleId: "role",
  hasSecret: true,
  autoUnlockedOnBoot: false,
  status: "unconfigured",
  statusMessage: "",
  vaultKeyMode: "local_password",
};

/** Answers for the settings page, which the demo does not have. */
function settingsAnswer({ method, path }: TestRequest, vault: Record<string, unknown> = openbao): unknown {
  switch (`${method} ${path}`) {
    case "GET /api/admin/users":
      return { users: [] };
    case "GET /api/admin/settings":
      return {};
    case "GET /api/admin/openbao":
      return vault;
    default:
      return undefined;
  }
}

async function fromMenu(label: string) {
  await press(de.header.profile);
  await press(label);
}

describe("lock and sign-out", () => {
  afterEach(closeApp);

  it("stays open and says why when the server refuses to lock", async () => {
    await openApp((request) => (request.path === "/api/auth/lock" ? failure("vault_kms_mode", 409) : undefined));
    await fromMenu(de.header.lockVault);
    assert.ok(pageText().includes(de.errors.vault_kms_mode));
    assert.ok(findButton(de.wealthHome.positionsTitle));
    assert.equal(document.getElementById("home-password"), null);
  });

  it("stays signed in and shows an error when the server cannot be reached", async () => {
    await openApp((request) => {
      if (request.path === "/api/auth/logout") {
        throw new TypeError("Failed to fetch");
      }
      return undefined;
    });
    await fromMenu(de.header.logout);
    assert.ok(pageText().includes(de.errors.generic));
    assert.equal(document.getElementById("home-password"), null);
  });

  it("locks when the server agrees", async () => {
    await openApp((request) => (request.path === "/api/auth/lock" ? new Response(null, { status: 204 }) : undefined));
    await fromMenu(de.header.lockVault);
    assert.ok(document.getElementById("home-password"));
  });

  it("offers no lock after the switch to OpenBao", async () => {
    await openApp((request) =>
      request.path === "/api/admin/openbao/enable"
        ? { ...openbao, enabled: true, status: "connected", vaultKeyMode: "openbao_kms" }
        : settingsAnswer(request),
    );
    await press(de.header.settings);
    await press(de.settings.vault);
    window.confirm = () => true;
    await press(de.settings.vaultSwitchToKms);
    await press(de.header.profile);
    assert.ok(findButton(de.header.logout));
    assert.equal(findButton(de.header.lockVault), undefined);
  });
});

describe("the open page after a new sign-in", () => {
  afterEach(closeApp);

  /** Open the app with a server that knows the session until `end` is called. */
  async function openSession() {
    let userId: string | null = "user-a";
    const status = () =>
      health({ authenticated: userId !== null, user: userId === null ? null : { ...TEST_USER, id: userId } });
    await openApp((request) => {
      switch (request.path) {
        case "/api/health":
          return status();
        case "/api/auth/login":
          userId = request.body.username ?? "user-a";
          return status();
        case "/api/auth/logout":
        case "/api/auth/lock":
          userId = null;
          return new Response(null, { status: 204 });
        case "/api/prices/refresh":
          return failure("unauthorized", 401);
        default:
          return undefined;
      }
    });
    await press(de.wealthHome.positionsTitle);
    assert.ok(onPositions());
    return {
      async expire() {
        userId = null;
        await fromMenu(de.header.refresh);
        assert.ok(pageText().includes(de.auth.sessionEnded));
      },
      signInElsewhere: (id: string) => {
        userId = id;
      },
    };
  }

  const onPositions = () => document.querySelector("h1")?.textContent === de.positions.title;

  async function signIn(id: string) {
    // A locked ledger asks for the household password only.
    const username = document.getElementById("home-username");
    if (username) {
      await fill(username, id);
    }
    await fill(document.getElementById("home-password"), "sample-password");
    await press(de.auth.login);
    assert.equal(document.getElementById("home-password"), null);
  }

  it("is the one from before when the session expired", async () => {
    const session = await openSession();
    await session.expire();
    await signIn("user-a");
    assert.ok(onPositions());
  });

  it("is the one from before after the way through single sign-on", async () => {
    const session = await openSession();
    await session.expire();
    session.signInElsewhere("user-a");
    await mountApp();
    assert.ok(onPositions());
  });

  it("is the home page for somebody else, also when the first person returns", async () => {
    const session = await openSession();
    await session.expire();
    await signIn("user-b");
    assert.ok(!onPositions());
    await session.expire();
    await signIn("user-a");
    assert.ok(!onPositions());
  });

  it("is the home page after a sign-out or a lock", async () => {
    for (const leave of [de.header.logout, de.header.lockVault]) {
      await openSession();
      await fromMenu(leave);
      await signIn("user-a");
      assert.ok(!onPositions());
    }
  });
});

describe("the switch from OpenBao back to a password", () => {
  afterEach(closeApp);

  it("shows the new recovery key until it is confirmed", async () => {
    const kms = { ...openbao, enabled: true, status: "connected", vaultKeyMode: "openbao_kms" };
    let mode = kms.vaultKeyMode;
    await openApp((request) => {
      if (request.path === "/api/health") {
        return health({ vaultKeyMode: mode });
      }
      if (request.path === "/api/admin/openbao/disable") {
        mode = openbao.vaultKeyMode;
        return { ...openbao, recoveryKey: "sample-recovery-key" };
      }
      return settingsAnswer(request, kms);
    });
    await press(de.header.settings);
    await press(de.settings.vault);
    window.confirm = () => true;
    await press(de.settings.vaultSwitchToLocal);
    await submit(document.getElementById("local-vault-password")?.closest("form"));

    assert.ok(pageText().includes(de.auth.recoveryTitle));
    assert.ok(pageText().includes("sample-recovery-key"));
    // A reload does not lose the key.
    await mountApp();
    assert.ok(pageText().includes("sample-recovery-key"));
    assert.equal(findButton(de.auth.recoveryContinue)?.disabled, true);
    await act(async () => document.querySelector<HTMLInputElement>("input[type=checkbox]")?.click());
    await press(de.auth.recoveryContinue);
    assert.ok(!pageText().includes("sample-recovery-key"));
    assert.ok(findButton(de.header.profile));
  });
});
