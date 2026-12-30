import { useEffect } from "react";

import { useI18n } from "../i18n";
import { UNDO_TIMEOUT_MS, type UndoKind } from "../undo";

export function UndoToast({
  toastId,
  kind,
  pending,
  error,
  onUndo,
  onDismiss,
}: {
  toastId: number;
  kind: UndoKind;
  pending: boolean;
  error: boolean;
  onUndo: () => void;
  onDismiss: () => void;
}) {
  const { t } = useI18n();

  useEffect(() => {
    if (pending) {
      return;
    }
    const timer = window.setTimeout(onDismiss, UNDO_TIMEOUT_MS);
    return () => window.clearTimeout(timer);
  }, [toastId, pending, onDismiss]);

  return (
    <div
      role="status"
      className="undo-toast fixed bottom-[calc(5.75rem+env(safe-area-inset-bottom))] left-[max(0.75rem,env(safe-area-inset-left))] right-[max(0.75rem,env(safe-area-inset-right))] z-50 flex items-center gap-3 rounded-2xl border border-line bg-card px-3 py-2 shadow-lg sm:inset-x-auto sm:bottom-4 sm:left-auto sm:right-4 sm:max-w-sm"
    >
      <p className="min-w-0 flex-1 text-sm text-ink">
        {error ? t("undo.failed") : kind === "deleted" ? t("undo.deleted") : t("undo.saved")}
      </p>
      <button
        type="button"
        disabled={pending}
        onClick={onUndo}
        className="min-h-11 shrink-0 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
      >
        {pending ? t("undo.restoring") : t("undo.action")}
      </button>
      <button
        type="button"
        onClick={onDismiss}
        aria-label={t("undo.dismiss")}
        className="inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-xl text-lg font-semibold text-muted hover:bg-sand hover:text-ink"
      >
        ×
      </button>
    </div>
  );
}
