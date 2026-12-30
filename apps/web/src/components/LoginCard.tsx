import { useRef, useState } from "react";

import { readFailure, startOidcLogin } from "../api";
import { useI18n } from "../i18n";
import { AuthCardHeader } from "./AuthCardHeader";

export function LoginCard({
  pending,
  error,
  oidcEnabled,
  oidcProviderName,
  vaultUnlocked,
  kmsMode = false,
  onSubmit,
  onForgot,
  onRetryOpenBao,
  navigate = (url) => {
    window.location.assign(url);
  },
}: {
  pending: boolean;
  error: string | null;
  oidcEnabled: boolean;
  oidcProviderName: string | null;
  vaultUnlocked: boolean;
  kmsMode?: boolean;
  onSubmit: (password: string, username?: string) => void;
  onForgot: () => void;
  onRetryOpenBao?: () => void;
  navigate?: (url: string) => void;
}) {
  const { t } = useI18n();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [ssoPending, setSsoPending] = useState(false);
  const [ssoError, setSsoError] = useState<string | null>(null);
  const ssoStarted = useRef(false);
  const showSso = oidcEnabled && vaultUnlocked;
  const provider = oidcProviderName && oidcProviderName.length > 0 ? oidcProviderName : "SSO";
  const shownError = ssoError ?? error;
  const busy = pending || ssoPending;
  const canSubmit = password.length > 0;
  const kmsLocked = kmsMode && !vaultUnlocked;

  async function startSso() {
    if (busy || ssoStarted.current) {
      return;
    }
    ssoStarted.current = true;
    setSsoPending(true);
    setSsoError(null);
    try {
      const authorizationUrl = await startOidcLogin();
      navigate(authorizationUrl);
    } catch (err) {
      const failure = readFailure(err);
      if (failure.code === "vault_locked" || failure.code === "locked") {
        setSsoError(t("auth.oidcVaultLocked"));
      } else {
        setSsoError(t("auth.oidcFailed"));
      }
      ssoStarted.current = false;
      setSsoPending(false);
    }
  }

  return (
    <div className="mx-auto flex min-h-dvh max-w-md flex-col justify-center px-[max(1.25rem,env(safe-area-inset-left))] py-10 pt-[calc(2.5rem+env(safe-area-inset-top))] pb-[calc(2.5rem+env(safe-area-inset-bottom))] pr-[max(1.25rem,env(safe-area-inset-right))]">
      <div className="rounded-2xl border border-line bg-card p-6 shadow-sm">
        <AuthCardHeader />
        <h1 className="font-serif text-xl text-ink">
          {kmsLocked ? t("auth.kmsLockedTitle") : vaultUnlocked ? t("auth.loginTitle") : t("auth.title")}
        </h1>
        <p className="mt-2 text-sm text-muted">
          {kmsLocked ? t("auth.kmsLockedDescription") : vaultUnlocked ? t("auth.loginDescription") : t("auth.unlockHint")}
        </p>
        {kmsLocked ? (
          <div className="mt-5 flex flex-col gap-3">
            {shownError ? (
              <p role="alert" className="text-sm text-clay">
                {shownError}
              </p>
            ) : null}
            <button
              type="button"
              disabled={busy}
              onClick={() => onRetryOpenBao?.()}
              className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
            >
              {pending ? t("auth.kmsRetryPending") : t("auth.kmsRetry")}
            </button>
          </div>
        ) : (
        <form
          className="mt-5 flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            onSubmit(password, vaultUnlocked || kmsMode ? username : undefined);
          }}
        >
          {vaultUnlocked || kmsMode ? (
            <>
              <label htmlFor="home-username" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
                {t("auth.username")}
              </label>
              <input
                id="home-username"
                type="text"
                autoComplete="username"
                value={username}
                onChange={(event) => setUsername(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
              />
            </>
          ) : null}
          <label htmlFor="home-password" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.password")}
          </label>
          <input
            id="home-password"
            type="password"
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
          />
          {shownError ? (
            <p role="alert" className="text-sm text-clay">
              {shownError}
            </p>
          ) : null}
          <button
            type="submit"
            disabled={busy || !canSubmit}
            className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
          >
            {pending ? t("auth.unlocking") : t("auth.login")}
          </button>
          {kmsMode ? null : (
            <button
              type="button"
              onClick={onForgot}
              className="min-h-11 text-sm font-semibold text-pine hover:underline"
            >
              {t("auth.forgot")}
            </button>
          )}
        </form>
        )}
        {showSso ? (
          <div className="mt-5 flex flex-col gap-3">
            <div className="flex items-center gap-3 text-xs uppercase tracking-[0.14em] text-muted">
              <span className="h-px flex-1 bg-line" />
              <span>{t("auth.or")}</span>
              <span className="h-px flex-1 bg-line" />
            </div>
            <button
              type="button"
              disabled={busy}
              onClick={() => {
                void startSso();
              }}
              className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm font-semibold text-ink hover:bg-card disabled:opacity-60"
            >
              {ssoPending ? t("auth.ssoPending") : t("auth.ssoLogin", { provider })}
            </button>
          </div>
        ) : null}
      </div>
    </div>
  );
}
