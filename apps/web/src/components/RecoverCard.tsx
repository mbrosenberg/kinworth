import { useState } from "react";

import { useI18n } from "../i18n";
import { AuthCardHeader } from "./AuthCardHeader";

export function RecoverCard({
  pending,
  error,
  onSubmit,
  onBack,
}: {
  pending: boolean;
  error: string | null;
  onSubmit: (recoveryKey: string, newPassword: string) => void;
  onBack: () => void;
}) {
  const { t } = useI18n();
  const [recoveryKey, setRecoveryKey] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  return (
    <div className="mx-auto flex min-h-dvh max-w-md flex-col justify-center px-[max(1.25rem,env(safe-area-inset-left))] py-10 pt-[calc(2.5rem+env(safe-area-inset-top))] pb-[calc(2.5rem+env(safe-area-inset-bottom))] pr-[max(1.25rem,env(safe-area-inset-right))]">
      <div className="rounded-2xl border border-line bg-card p-6 shadow-sm">
        <AuthCardHeader />
        <h1 className="font-serif text-xl text-ink">{t("auth.recoverTitle")}</h1>
        <p className="mt-2 text-sm text-muted">{t("auth.recoverDescription")}</p>
        <form
          className="mt-5 flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            onSubmit(recoveryKey, newPassword);
          }}
        >
          <label htmlFor="recovery-key" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.recoveryKey")}
          </label>
          <input
            id="recovery-key"
            type="text"
            autoComplete="off"
            value={recoveryKey}
            onChange={(event) => setRecoveryKey(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 font-mono text-base sm:text-sm"
          />
          <label htmlFor="recover-password" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.newPassword")}
          </label>
          <input
            id="recover-password"
            type="password"
            autoComplete="new-password"
            value={newPassword}
            onChange={(event) => setNewPassword(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
          />
          <label htmlFor="recover-password-confirm" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.passwordConfirm")}
          </label>
          <input
            id="recover-password-confirm"
            type="password"
            autoComplete="new-password"
            value={confirm}
            onChange={(event) => setConfirm(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
          />
          {error ? (
            <p role="alert" className="text-sm text-clay">
              {error}
            </p>
          ) : confirm.length > 0 && confirm !== newPassword ? (
            <p role="alert" className="text-sm text-clay">
              {t("auth.passwordMismatch")}
            </p>
          ) : null}
          <button
            type="submit"
            disabled={pending || recoveryKey.length === 0 || newPassword.length === 0 || confirm !== newPassword}
            className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
          >
            {pending ? t("auth.recoverPending") : t("auth.recoverSubmit")}
          </button>
          <button type="button" onClick={onBack} className="min-h-11 text-sm font-semibold text-pine hover:underline">
            {t("auth.backToLogin")}
          </button>
        </form>
      </div>
    </div>
  );
}
