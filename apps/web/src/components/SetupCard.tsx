import { useState } from "react";

import { useI18n } from "../i18n";
import { AuthCardHeader } from "./AuthCardHeader";

export function SetupCard({
  pending,
  error,
  hasExistingData,
  openbaoAvailable,
  onSubmit,
}: {
  pending: boolean;
  error: string | null;
  hasExistingData: boolean;
  openbaoAvailable: boolean;
  onSubmit: (password: string, passwordConfirm: string, setupCode: string, mode: "local_password" | "openbao_kms") => void;
}) {
  const { t } = useI18n();
  const [mode, setMode] = useState<"local_password" | "openbao_kms">("local_password");
  const [password, setPassword] = useState("");
  const [passwordConfirm, setPasswordConfirm] = useState("");
  const [setupCode, setSetupCode] = useState("");
  const kms = mode === "openbao_kms";
  return (
    <div className="mx-auto flex min-h-dvh max-w-md flex-col justify-center px-[max(1.25rem,env(safe-area-inset-left))] py-10 pt-[calc(2.5rem+env(safe-area-inset-top))] pb-[calc(2.5rem+env(safe-area-inset-bottom))] pr-[max(1.25rem,env(safe-area-inset-right))]">
      <div className="rounded-2xl border border-line bg-card p-6 shadow-sm">
        <AuthCardHeader />
        <h1 className="font-serif text-xl text-ink">{openbaoAvailable ? t("auth.setupModeTitle") : t("auth.setupTitle")}</h1>
        <p className="mt-2 text-sm text-muted">
          {openbaoAvailable ? t("auth.setupModeDescription") : t("auth.setupDescription")}
        </p>
        {hasExistingData ? <p className="mt-2 text-sm text-muted">{t("auth.setupExisting")}</p> : null}
        {openbaoAvailable ? (
          <div className="mt-4 grid gap-2">
            <button
              type="button"
              aria-pressed={!kms}
              onClick={() => setMode("local_password")}
              className={`rounded-xl px-3 py-3 text-left ${!kms ? "bg-pine-soft text-pine" : "bg-sand text-ink"}`}
            >
              <span className="block text-sm font-semibold">{t("auth.setupModeLocal")}</span>
              <span className="mt-1 block text-xs">{t("auth.setupModeLocalHint")}</span>
            </button>
            <button
              type="button"
              aria-pressed={kms}
              onClick={() => setMode("openbao_kms")}
              className={`rounded-xl px-3 py-3 text-left ${kms ? "bg-pine-soft text-pine" : "bg-sand text-ink"}`}
            >
              <span className="block text-sm font-semibold">{t("auth.setupModeKms")}</span>
              <span className="mt-1 block text-xs">{t("auth.setupModeKmsHint")}</span>
            </button>
          </div>
        ) : null}
        <form
          className="mt-5 flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            onSubmit(password, passwordConfirm, setupCode, mode);
          }}
        >
          <label htmlFor="setup-code" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.setupCode")}
          </label>
          <input
            id="setup-code"
            type="text"
            autoComplete="off"
            autoCapitalize="characters"
            spellCheck={false}
            value={setupCode}
            onChange={(event) => setSetupCode(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 font-mono text-base sm:text-sm"
          />
          <p className="text-xs text-muted">{t("auth.setupCodeHint")}</p>
          <label htmlFor="setup-password" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {kms ? t("auth.setupAdminPassword") : t("auth.password")}
          </label>
          <input
            id="setup-password"
            type="password"
            autoComplete="new-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
          />
          <label htmlFor="setup-password-confirm" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.passwordConfirm")}
          </label>
          <input
            id="setup-password-confirm"
            type="password"
            autoComplete="new-password"
            value={passwordConfirm}
            onChange={(event) => setPasswordConfirm(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
          />
          <p className="text-xs text-muted">{kms ? t("auth.setupAdminHint") : t("auth.passwordHint")}</p>
          {error ? (
            <p role="alert" className="text-sm text-clay">
              {error}
            </p>
          ) : null}
          <button
            type="submit"
            disabled={pending || setupCode.trim().length === 0 || password.length === 0 || passwordConfirm.length === 0}
            className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
          >
            {pending ? t("auth.setupPending") : kms ? t("auth.setupKmsSubmit") : t("auth.setupSubmit")}
          </button>
        </form>
      </div>
    </div>
  );
}
