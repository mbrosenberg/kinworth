import { useState } from "react";

import { useI18n } from "../i18n";

export function ChangePasswordCard({
  pending,
  error,
  onSubmit,
  onCancel,
}: {
  pending: boolean;
  error: string | null;
  onSubmit: (currentPassword: string, newPassword: string) => void;
  onCancel: () => void;
}) {
  const { t } = useI18n();
  const [currentPassword, setCurrentPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirm, setConfirm] = useState("");
  return (
    <div className="fixed inset-0 z-40 flex items-end justify-center bg-scrim p-4 sm:items-center">
      <div className="w-full max-w-md rounded-2xl border border-line bg-card p-6 shadow-sm">
        <h2 className="font-serif text-xl text-ink">{t("auth.changeTitle")}</h2>
        <form
          className="mt-4 flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
            onSubmit(currentPassword, newPassword);
          }}
        >
          <label htmlFor="current-password" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.currentPassword")}
          </label>
          <input
            id="current-password"
            type="password"
            autoComplete="current-password"
            value={currentPassword}
            onChange={(event) => setCurrentPassword(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
          />
          <label htmlFor="new-password" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.newPassword")}
          </label>
          <input
            id="new-password"
            type="password"
            autoComplete="new-password"
            value={newPassword}
            onChange={(event) => setNewPassword(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-base sm:text-sm"
          />
          <label htmlFor="new-password-confirm" className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("auth.passwordConfirm")}
          </label>
          <input
            id="new-password-confirm"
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
          <div className="flex flex-wrap gap-2">
            <button
              type="submit"
              disabled={pending || currentPassword.length === 0 || newPassword.length === 0 || confirm !== newPassword}
              className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
            >
              {pending ? t("auth.changePending") : t("auth.changeSubmit")}
            </button>
            <button
              type="button"
              onClick={onCancel}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand"
            >
              {t("auth.cancel")}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
