/** Map an `oidc_error` query value to a German catalog key. */
export function oidcErrorKey(
  code: string | null,
): "auth.oidcUnauthorized" | "auth.oidcVaultLocked" | "auth.oidcFailed" | null {
  if (!code) {
    return null;
  }
  if (code === "unauthorized") {
    return "auth.oidcUnauthorized";
  }
  if (code === "vault_locked") {
    return "auth.oidcVaultLocked";
  }
  return "auth.oidcFailed";
}

let consumedOidcError: string | undefined;

/** Read `oidc_error` from the current URL and strip it without reloading. */
export function consumeOidcError(): string | null {
  if (typeof window === "undefined") {
    return null;
  }
  // Keep the consumed code so a Strict Mode remount still surfaces the error
  // after the query parameter has already been stripped.
  if (consumedOidcError !== undefined) {
    return consumedOidcError;
  }
  const url = new URL(window.location.href);
  const code = url.searchParams.get("oidc_error");
  if (!code) {
    return null;
  }
  url.searchParams.delete("oidc_error");
  const next = `${url.pathname}${url.search}${url.hash}`;
  window.history.replaceState({}, "", next);
  consumedOidcError = code;
  return code;
}

/** Reset the in-memory OIDC error cache. Used by tests. */
export function resetConsumedOidcError(): void {
  consumedOidcError = undefined;
}
