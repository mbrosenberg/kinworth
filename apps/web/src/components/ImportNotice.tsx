import { useI18n } from "../i18n";
import type { ImportSkippedRow } from "../types";

/** Skipped rows listed in full before the rest is summarized as a count. */
const LISTED_SKIPPED_ROWS = 5;

/**
 * Result of a statement import.
 *
 * Rows of a type the ledger does not model are left out by the server. They
 * are named here with their line number so the user can check that nothing
 * they care about is missing.
 */
export function ImportNotice({
  parsed,
  inserted,
  duplicates,
  sourceName,
  skippedRows,
}: {
  parsed: number;
  inserted: number;
  duplicates: number;
  sourceName: string | null;
  skippedRows: ImportSkippedRow[];
}) {
  const { t } = useI18n();
  const hasSkipped = skippedRows.length > 0;
  const listed = skippedRows.slice(0, LISTED_SKIPPED_ROWS);
  const unlisted = skippedRows.length - listed.length;
  return (
    <div
      role="status"
      className={`rounded-xl px-3 py-2 text-sm ${hasSkipped ? "bg-gold-soft text-gold" : "bg-pine-soft text-pine"}`}
    >
      <p>
        {t("import.success", {
          parsed: String(parsed),
          inserted: String(inserted),
          skipped: String(duplicates),
        })}
        {sourceName ? <span className="ml-2 font-mono text-xs">{sourceName}</span> : null}
      </p>
      {hasSkipped ? (
        <>
          <p className="mt-1">
            {skippedRows.length === 1
              ? t("import.skippedOne")
              : t("import.skippedMany", { count: String(skippedRows.length) })}
          </p>
          <ul className="mt-1 space-y-0.5 font-mono text-xs">
            {listed.map((row) => (
              <li key={row.line}>{t("import.skippedRow", { line: String(row.line), type: row.rowType })}</li>
            ))}
            {unlisted > 0 ? <li>{t("import.skippedMore", { count: String(unlisted) })}</li> : null}
          </ul>
        </>
      ) : null}
    </div>
  );
}
