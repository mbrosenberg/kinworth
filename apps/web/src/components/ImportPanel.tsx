import { useState } from "react";

import { accountPillarBadge, formatAccountDisplayLabel } from "../accountDisplay";
import { memberLabel, transactionKindLabel, useI18n } from "../i18n";
import { formatAmount, formatDate } from "../i18n/format";
import {
  type AccountInput,
  type AccountSnapshot,
  type BrokerAccountKey,
  type FamilyMember,
  type ImportPreview,
} from "../types";

export function ImportPanel({
  accountKey,
  accounts,
  members,
  pending,
  awaitingAccount,
  previewing,
  preview,
  fileName,
  onAccount,
  onCreateAccount,
  onFile,
  onConfirm,
  onCancelPreview,
}: {
  accountKey: BrokerAccountKey;
  accounts: AccountSnapshot[];
  members: FamilyMember[];
  pending: boolean;
  /** A new depot is not selected yet, so nothing may be imported. */
  awaitingAccount: boolean;
  previewing: boolean;
  preview: ImportPreview | null;
  fileName: string | null;
  onAccount: (accountKey: BrokerAccountKey) => void;
  onCreateAccount: (input: AccountInput) => void;
  onFile: (file: File) => void;
  onConfirm: () => void;
  onCancelPreview: () => void;
}) {
  const { t, locale } = useI18n();
  const brokerAccounts = accounts.filter((account) => account.kind === "broker");
  const [creating, setCreating] = useState(false);
  const [name, setName] = useState("");
  const [institution, setInstitution] = useState("");
  const [category, setCategory] = useState("free_assets");
  const [ownerId, setOwnerId] = useState(members[0]?.id ?? 0);
  const busy = pending || awaitingAccount || previewing;
  const selectedAccount =
    brokerAccounts.find((account) => account.key === accountKey) ?? brokerAccounts[0];
  const selectedKey = selectedAccount?.key ?? accountKey;
  const targetAccount = selectedAccount
    ? formatAccountDisplayLabel(selectedAccount, members, locale)
    : preview
      ? preview.accountName
      : accountKey;

  return (
    <section>
      <p className="text-sm text-muted">
        {t("import.description")}{" "}
        <a href="/depot-template.csv" download className="font-semibold text-pine underline">
          {t("import.template")}
        </a>
      </p>
      <div className="mt-4 flex flex-wrap items-end gap-3">
        <div>
          <label htmlFor="import-account" className="block text-xs font-semibold uppercase tracking-[0.14em] text-muted">
            {t("import.accountLabel")}
          </label>
          <select
            id="import-account"
            value={selectedKey}
            disabled={busy}
            onChange={(event) => onAccount(event.target.value)}
            className="mt-2 rounded-xl border border-line bg-card min-h-11 px-3 py-2 text-base sm:text-sm"
          >
            {brokerAccounts.map((account) => (
              <option key={account.key} value={account.key}>
                {formatAccountDisplayLabel(account, members, locale)}
                {` · ${accountPillarBadge(account, locale)}`}
              </option>
            ))}
          </select>
        </div>
        <label className="inline-flex min-h-11 items-center rounded-xl border border-pine px-4 py-2 text-sm font-semibold text-pine transition hover:bg-pine-soft">
          {previewing ? t("import.previewing") : pending ? t("import.importing") : preview ? t("import.chooseOther") : t("import.choose")}
          <input
            type="file"
            accept=".csv"
            disabled={busy}
            aria-label={preview ? t("import.chooseOther") : t("import.choose")}
            className="sr-only"
            onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) {
                onFile(file);
              }
            }}
          />
        </label>
      </div>
      {awaitingAccount ? (
        <p role="status" className="mt-3 text-sm text-muted">
          {t("import.awaitingAccount")}
        </p>
      ) : null}
      {preview ? (
        <ImportPreviewCard
          preview={preview}
          fileName={fileName}
          targetAccount={targetAccount}
          pending={pending}
          disabled={busy}
          onConfirm={onConfirm}
          onCancel={onCancelPreview}
        />
      ) : null}
      <div className="mt-5 rounded-xl border border-line p-4">
        <button
          type="button"
          className="text-sm font-semibold text-pine"
          onClick={() => setCreating((value) => !value)}
        >
          {t("import.newAccount")}
        </button>
        {creating ? (
          <form
            className="mt-3 grid gap-2 sm:grid-cols-2"
            onSubmit={(event) => {
              event.preventDefault();
              if (!name.trim()) {
                return;
              }
              onCreateAccount({
                name: name.trim(),
                kind: "broker",
                category,
                ownerId: ownerId || null,
                institution: institution.trim() || null,
              });
              setName("");
              setInstitution("");
              setCreating(false);
            }}
          >
            <input
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder={t("import.name")}
              className="rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm"
            />
            <input
              value={institution}
              onChange={(event) => setInstitution(event.target.value)}
              placeholder={t("import.institution")}
              className="rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm"
            />
            <select
              value={category}
              onChange={(event) => setCategory(event.target.value)}
              className="rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm"
              aria-label={t("import.category")}
            >
              <option value="free_assets">{t("accounts.free")}</option>
              <option value="pillar3a">{t("accounts.pillar")}</option>
              <option value="pillar2">{t("pillars.pillar2Title")}</option>
            </select>
            <select
              value={ownerId}
              onChange={(event) => setOwnerId(Number(event.target.value))}
              className="rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm"
              aria-label={t("import.owner")}
            >
              {members.map((member) => (
                <option key={member.id} value={member.id}>
                  {memberLabel(locale, member.name)}
                </option>
              ))}
            </select>
            <button type="submit" disabled={pending || awaitingAccount} className="rounded-xl bg-pine-fill min-h-11 px-3 py-2 text-base sm:text-sm font-semibold text-white">
              {t("import.createAndSelect")}
            </button>
          </form>
        ) : null}
      </div>
    </section>
  );
}

function ImportPreviewCard({
  preview,
  fileName,
  targetAccount,
  pending,
  disabled,
  onConfirm,
  onCancel,
}: {
  preview: ImportPreview;
  fileName: string | null;
  targetAccount: string;
  pending: boolean;
  disabled: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  const { t, locale } = useI18n();
  const skipped = preview.skipped ?? [];
  const unknownCurrencies = preview.unknownCurrencies ?? [];
  const canImport = preview.newRows > 0 && !disabled;
  const period =
    preview.dateFrom && preview.dateTo
      ? `${formatDate(locale, preview.dateFrom)} – ${formatDate(locale, preview.dateTo)}`
      : t("import.periodEmpty");

  return (
    <div className="mt-5 rounded-xl border border-line bg-card p-4" data-testid="import-preview">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h3 className="text-sm font-semibold text-ink">{t("import.previewTitle")}</h3>
        {fileName ? <span className="font-mono text-xs text-muted">{fileName}</span> : null}
      </div>
      <dl className="mt-3 grid gap-2 text-sm sm:grid-cols-2">
        <div>
          <dt className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("import.brokerProfile")}</dt>
          <dd className="mt-1">{preview.brokerProfile}</dd>
        </div>
        <div>
          <dt className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("import.targetAccount")}</dt>
          <dd className="mt-1">{targetAccount}</dd>
        </div>
        <div className="sm:col-span-2">
          <dt className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("import.period")}</dt>
          <dd className="mt-1">{period}</dd>
        </div>
      </dl>
      {preview.accountWouldBeCreated ? (
        <p className="mt-2 text-sm text-muted">{t("import.newAccountHint")}</p>
      ) : null}
      <div className="mt-4 grid grid-cols-3 gap-2 text-center">
        <PreviewCount label={t("import.newRows")} value={preview.newRows} />
        <PreviewCount label={t("import.duplicateRows")} value={preview.duplicateRows} />
        <PreviewCount label={t("import.skippedCount")} value={preview.skippedRows} />
      </div>
      {preview.securities.length > 0 ? (
        <div className="mt-4">
          <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("import.securities")}</p>
          <ul className="mt-2 flex flex-wrap gap-2">
            {preview.securities.map((security) => (
              <li
                key={`${security.isin ?? security.symbol ?? security.name}`}
                className="rounded-full border border-line px-3 py-1 text-xs"
              >
                {security.isin ?? security.symbol ?? security.name}
                <span className="ml-1 text-muted">· {formatAmount(locale, String(security.newRows), 0)}</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {preview.warnings.length > 0 || skipped.length > 0 || unknownCurrencies.length > 0 ? (
        <div className="mt-4 rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
          <p className="font-semibold">{t("import.warnings")}</p>
          <ul className="mt-1 space-y-0.5">
            {skipped.map((row) => (
              <li key={`skipped-${row.line}`}>{t("import.skippedRow", { line: String(row.line), type: row.rowType })}</li>
            ))}
            {unknownCurrencies.map((currency) => (
              <li key={`currency-${currency}`}>{t("import.unknownCurrency", { currency })}</li>
            ))}
            {preview.warnings
              .filter((warning) => !isCoveredWarning(warning, skipped.length > 0, unknownCurrencies.length > 0, preview.accountWouldBeCreated))
              .map((warning) => (
                <li key={warning}>{warning}</li>
              ))}
          </ul>
        </div>
      ) : null}
      {preview.sampleNewRows.length > 0 ? (
        <div className="mt-4">
          <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("import.sampleRows")}</p>
          <ul className="mt-2 space-y-1 text-sm">
            {preview.sampleNewRows.map((row, index) => (
              <li key={`${row.date}-${row.type}-${index}`} className="flex flex-wrap justify-between gap-2">
                <span>
                  {formatDate(locale, row.date)} · {transactionKindLabel(locale, row.type)} ·{" "}
                  {row.isin ?? row.symbol ?? row.securityName}
                </span>
                <span>
                  {formatAmount(locale, row.amount)} {row.currency}
                </span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      {preview.newRows === 0 ? <p className="mt-4 text-sm text-muted">{t("import.noNewRows")}</p> : null}
      <div className="mt-4 flex flex-wrap gap-2">
        <button
          type="button"
          disabled={!canImport}
          onClick={onConfirm}
          className="rounded-xl bg-pine-fill min-h-11 px-4 py-2 text-sm font-semibold text-white disabled:cursor-not-allowed disabled:opacity-50"
        >
          {pending ? t("import.importing") : t("import.confirm")}
        </button>
        <button
          type="button"
          disabled={pending}
          onClick={onCancel}
          className="rounded-xl border border-line min-h-11 px-4 py-2 text-sm font-semibold"
        >
          {t("import.cancel")}
        </button>
      </div>
    </div>
  );
}

function PreviewCount({ label, value }: { label: string; value: number }) {
  const { locale } = useI18n();
  return (
    <div className="rounded-xl bg-sand px-2 py-2">
      <p className="text-lg font-semibold">{formatAmount(locale, String(value), 0)}</p>
      <p className="text-xs text-muted">{label}</p>
    </div>
  );
}

function isCoveredWarning(
  warning: string,
  hasSkipped: boolean,
  hasUnknownCurrency: boolean,
  accountWouldBeCreated: boolean,
): boolean {
  if (hasSkipped && warning.includes("unsupported transaction type")) {
    return true;
  }
  if (hasUnknownCurrency && warning.includes("Unknown currency")) {
    return true;
  }
  if (accountWouldBeCreated && warning.includes("would be created")) {
    return true;
  }
  return false;
}
