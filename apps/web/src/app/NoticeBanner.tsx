import { ImportNotice } from "../components/ImportNotice";
import { isErrorCode, useI18n, type MessageKey } from "../i18n";
import type { Notice } from "./useNotice";

/** Confirmation shown after an action that needs no further detail. */
const SAVED_NOTICE_KEYS = {
  saved: "cash.saved",
  changed: "undo.saved",
  snapshot: "history.recorded",
  monthly: "timeline.marked",
  ticker: "detailTicker.saved",
  price: "detailPrice.saved",
  priceCleared: "detailPrice.cleared",
  alias: "detailAlias.saved",
  undone: "undo.restored",
} as const satisfies Partial<Record<Notice["kind"], MessageKey>>;

type SavedNotice = Extract<Notice, { kind: keyof typeof SAVED_NOTICE_KEYS }>;

function isSavedNotice(notice: Notice): notice is SavedNotice {
  return notice.kind in SAVED_NOTICE_KEYS;
}

export function NoticeBanner({
  notice,
  onRetry,
}: {
  notice: Exclude<Notice, { kind: "refreshed" }> | null;
  onRetry: () => void;
}) {
  const { t } = useI18n();
  if (!notice) {
    return null;
  }
  if (isSavedNotice(notice)) {
    return (
      <p role="status" className="rounded-xl bg-pine-soft px-3 py-2 text-sm text-pine">
        {t(SAVED_NOTICE_KEYS[notice.kind])}
      </p>
    );
  }
  if (notice.kind === "historyImported") {
    return (
      <p role="status" className="rounded-xl bg-pine-soft px-3 py-2 text-sm text-pine">
        {t("timeline.imported", { imported: notice.imported, skipped: notice.skipped })}
      </p>
    );
  }
  if (notice.kind === "imported") {
    return (
      <ImportNotice
        parsed={notice.report.parsed}
        inserted={notice.report.inserted}
        duplicates={notice.report.duplicatesSkipped}
        sourceName={notice.report.sourceName}
        skippedRows={notice.report.skippedRows ?? []}
      />
    );
  }
  const failure = notice.kind === "error" ? notice.failure : null;
  const key: MessageKey =
    failure === null ? "common.outdated" : isErrorCode(failure.code) ? `errors.${failure.code}` : "errors.generic";
  const showDetail =
    failure !== null &&
    failure.detail.length > 0 &&
    (failure.code === "invalid_csv" || failure.code === "unreadable_file");
  return (
    <div role="alert" className="rounded-xl bg-clay-soft px-3 py-2 text-sm text-clay">
      <p>{t(key)}</p>
      {showDetail ? <p className="mt-1 font-mono text-xs">{failure.detail}</p> : null}
      <button type="button" onClick={onRetry} className="mt-2 font-semibold underline">
        {t("common.retry")}
      </button>
    </div>
  );
}
