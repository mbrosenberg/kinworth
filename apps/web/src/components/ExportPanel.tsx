import { useState } from "react";

import { formatAccountDisplayLabel } from "../accountDisplay";
import { downloadExport, downloadTransactions, readFailure, type ExportFile } from "../api";
import { isErrorCode, useI18n, type MessageKey } from "../i18n";
import type { AccountSnapshot, FamilyMember } from "../types";

const FILES: { file: ExportFile; title: MessageKey; hint: MessageKey }[] = [
  { file: "holdings", title: "export.holdings", hint: "export.holdingsHint" },
  { file: "cash", title: "export.cash", hint: "export.cashHint" },
  { file: "net-worth", title: "export.netWorth", hint: "export.netWorthHint" },
  { file: "cash-flow", title: "export.cashFlow", hint: "export.cashFlowHint" },
  { file: "other-assets", title: "export.otherAssets", hint: "export.otherAssetsHint" },
  { file: "planning", title: "export.planning", hint: "export.planningHint" },
  { file: "allocation", title: "export.allocation", hint: "export.allocationHint" },
];

/** The CSV files that anyone signed in may take along. */
export function ExportPanel({ accounts, members }: { accounts: AccountSnapshot[]; members: FamilyMember[] }) {
  const { t, locale } = useI18n();
  const [loading, setLoading] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function start(id: string, download: () => unknown) {
    setLoading(id);
    setError(null);
    try {
      await download();
    } catch (err) {
      const { code } = readFailure(err);
      setError(t(isErrorCode(code) ? `errors.${code}` : "errors.generic"));
    } finally {
      setLoading(null);
    }
  }

  const rows = [
    ...accounts
      .filter((account) => account.kind === "broker")
      .map((account) => ({
        id: `depot-${account.key}`,
        title: t("export.transactions", { account: formatAccountDisplayLabel(account, members, locale) }),
        hint: t("export.transactionsHint"),
        download: () => downloadTransactions(account.key),
      })),
    ...FILES.map(({ file, title, hint }) => ({
      id: file,
      title: t(title),
      hint: t(hint),
      download: () => downloadExport(file),
    })),
  ];

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <p className="text-sm text-muted">{t("export.intro")}</p>
      <p className="rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">{t("export.unencrypted")}</p>
      {error ? (
        <p role="alert" className="rounded-xl bg-clay-soft px-3 py-2 text-sm text-clay">
          {error}
        </p>
      ) : null}
      <ul className="divide-y divide-line/70">
        {rows.map((row) => (
          <li key={row.id} className="flex flex-wrap items-center justify-between gap-3 py-3">
            <div className="min-w-0 flex-1 basis-48">
              <p className="break-words font-semibold text-ink">{row.title}</p>
              <p className="mt-1 text-sm text-muted">{row.hint}</p>
            </div>
            <button
              type="button"
              disabled={loading !== null}
              aria-label={`${t("export.download")}: ${row.title}`}
              onClick={() => void start(row.id, row.download)}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand disabled:opacity-60"
            >
              {loading === row.id ? t("export.loading") : t("export.download")}
            </button>
          </li>
        ))}
      </ul>
    </div>
  );
}
