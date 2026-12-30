import { useState } from "react";

import { useI18n } from "../i18n";
import { AuthCardHeader } from "./AuthCardHeader";

export function RecoveryKeyCard({
  recoveryKey,
  onContinue,
}: {
  recoveryKey: string;
  onContinue: () => void;
}) {
  const { t } = useI18n();
  const [saved, setSaved] = useState(false);
  const [copied, setCopied] = useState(false);

  async function copyKey() {
    try {
      await navigator.clipboard.writeText(recoveryKey);
      setCopied(true);
    } catch {
      setCopied(false);
    }
  }

  return (
    <div className="mx-auto flex min-h-dvh max-w-md flex-col justify-center px-[max(1.25rem,env(safe-area-inset-left))] py-10 pt-[calc(2.5rem+env(safe-area-inset-top))] pb-[calc(2.5rem+env(safe-area-inset-bottom))] pr-[max(1.25rem,env(safe-area-inset-right))]">
      <div className="rounded-2xl border border-line bg-card p-6 shadow-sm">
        <AuthCardHeader />
        <h1 className="font-serif text-xl text-ink">{t("auth.recoveryTitle")}</h1>
        <p className="mt-2 text-sm text-muted">{t("auth.recoveryDescription")}</p>
        <p className="mt-4 break-all rounded-xl border border-line bg-paper px-3 py-3 font-mono text-sm text-ink">
          {recoveryKey}
        </p>
        <button
          type="button"
          onClick={() => void copyKey()}
          className="mt-3 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand"
        >
          {copied ? t("auth.recoveryCopied") : t("auth.recoveryCopy")}
        </button>
        <label className="mt-4 flex items-start gap-2 text-sm text-ink">
          <input
            type="checkbox"
            checked={saved}
            onChange={(event) => setSaved(event.target.checked)}
            className="mt-1"
          />
          <span>{t("auth.recoveryConfirm")}</span>
        </label>
        <button
          type="button"
          disabled={!saved}
          onClick={onContinue}
          className="mt-4 min-h-11 w-full rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
        >
          {t("auth.recoveryContinue")}
        </button>
      </div>
    </div>
  );
}
