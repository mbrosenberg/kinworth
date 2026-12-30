import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { consumeOidcError, oidcErrorKey, resetConsumedOidcError } from "./oidcError";

describe("OIDC login errors", () => {
  it("maps known callback errors to catalog keys", () => {
    assert.equal(oidcErrorKey("unauthorized"), "auth.oidcUnauthorized");
    assert.equal(oidcErrorKey("vault_locked"), "auth.oidcVaultLocked");
    assert.equal(oidcErrorKey("invalid_state"), "auth.oidcFailed");
    assert.equal(oidcErrorKey(null), null);
  });

  it("returns the same consumed error after the query parameter is stripped", () => {
    resetConsumedOidcError();
    const previousWindow = globalThis.window;
    const location = new URL("http://localhost/?oidc_error=invalid_state");
    const history = {
      replaceState(_state: unknown, _title: string, url: string) {
        location.href = new URL(url, "http://localhost/").href;
      },
    };
    Object.defineProperty(globalThis, "window", {
      configurable: true,
      value: { location, history },
    });
    try {
      assert.equal(consumeOidcError(), "invalid_state");
      assert.equal(location.search.includes("oidc_error"), false);
      assert.equal(consumeOidcError(), "invalid_state");
    } finally {
      resetConsumedOidcError();
      Object.defineProperty(globalThis, "window", {
        configurable: true,
        value: previousWindow,
      });
    }
  });
});
