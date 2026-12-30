import { useState } from "react";

import { useI18n } from "../i18n";
import { formatMoney } from "../i18n/format";
import type { AccountSnapshot, Pillar2AnnualEntry } from "../types";
import { displayAmount, isAmount, normalizeAmount } from "./hubFormat";
import { HUB_INPUT, HUB_PRIMARY_BUTTON, HUB_SECONDARY_BUTTON, IconButton } from "./HubParts";

export function HubPillar2Years({
  account,
  pending,
  onSave,
  onDelete,
}: {
  account: AccountSnapshot;
  pending: boolean;
  onSave: (accountKey: string, year: number, valueChf: string) => void;
  onDelete: (accountKey: string, year: number) => void;
}) {
  const { t, locale } = useI18n();
  const entries = [...(account.pillar2Entries ?? [])].sort((left, right) => right.year - left.year);
  const [year, setYear] = useState(String(new Date().getFullYear()));
  const [value, setValue] = useState("");
  const [editingYear, setEditingYear] = useState<number | null>(null);
  const [editValue, setEditValue] = useState("");
  const [invalid, setInvalid] = useState(false);

  function cancelEdit() {
    setEditingYear(null);
    setEditValue("");
    setInvalid(false);
  }

  return (
    <div className="space-y-2">
      <p className="text-sm font-semibold">{t("hub.pillar2Years")}</p>
      {entries.length > 0 ? (
        <ul className="space-y-1.5">
          {entries.map((entry) => (
            <li key={entry.year} className="flex flex-wrap items-center gap-2">
              {editingYear === entry.year ? (
                <form
                  className="flex min-w-0 flex-1 flex-wrap items-center gap-2"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (!isAmount(editValue) || Number(normalizeAmount(editValue)) < 0) {
                      setInvalid(true);
                      return;
                    }
                    onSave(account.key, entry.year, normalizeAmount(editValue));
                    setEditingYear(null);
                    setInvalid(false);
                  }}
                  onKeyDown={(event) => {
                    if (event.key === "Escape") {
                      event.preventDefault();
                      cancelEdit();
                    }
                  }}
                >
                  <span className="w-14 text-sm font-semibold">{entry.year}</span>
                  <input
                    value={editValue}
                    onChange={(event) => setEditValue(event.target.value)}
                    aria-label={t("hub.pillar2Value")}
                    className={`${HUB_INPUT} min-w-0 flex-1`}
                  />
                  <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
                    {t("hub.pillar2Save")}
                  </button>
                  <button type="button" onClick={cancelEdit} className={HUB_SECONDARY_BUTTON}>
                    {t("hub.pillar2Cancel")}
                  </button>
                </form>
              ) : (
                <>
                  <p className="min-w-0 flex-1 text-sm">
                    {entry.year} — CHF {formatMoney(locale, entry.valueChf)}
                  </p>
                  <IconButton
                    label={t("hub.pillar2Edit", { year: String(entry.year) })}
                    onClick={() => {
                      setEditingYear(entry.year);
                      setEditValue(displayAmount(entry.valueChf));
                      setInvalid(false);
                    }}
                  >
                    ✎
                  </IconButton>
                  <IconButton
                    label={t("hub.pillar2Delete", { year: String(entry.year) })}
                    danger
                    onClick={() => onDelete(account.key, entry.year)}
                  >
                    ×
                  </IconButton>
                </>
              )}
            </li>
          ))}
        </ul>
      ) : null}
      <form
        className="flex flex-wrap items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          const parsedYear = Number(year);
          if (!Number.isInteger(parsedYear) || parsedYear < 1970 || parsedYear > 2100 || !isAmount(value) || Number(normalizeAmount(value)) < 0) {
            setInvalid(true);
            return;
          }
          onSave(account.key, parsedYear, normalizeAmount(value));
          setValue("");
          setInvalid(false);
        }}
      >
        <label className="grid gap-1 text-xs text-muted">
          {t("hub.pillar2Year")}
          <input
            value={year}
            onChange={(event) => setYear(event.target.value)}
            inputMode="numeric"
            aria-label={t("hub.pillar2Year")}
            className={`${HUB_INPUT} w-24`}
          />
        </label>
        <label className="grid min-w-0 flex-1 gap-1 text-xs text-muted">
          {t("hub.pillar2Value")}
          <input
            value={value}
            onChange={(event) => setValue(event.target.value)}
            inputMode="decimal"
            aria-label={t("hub.pillar2Value")}
            className={HUB_INPUT}
          />
        </label>
        <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
          {t("hub.pillar2Save")}
        </button>
      </form>
      {invalid ? <p className="text-sm text-clay">{t("hub.pillar2Invalid")}</p> : null}
    </div>
  );
}

export function pillar2StandYear(account: AccountSnapshot): number | null {
  if (account.latestPillar2Year != null) {
    return account.latestPillar2Year;
  }
  const years = (account.pillar2Entries ?? []).map((entry: Pillar2AnnualEntry) => entry.year);
  return years.length === 0 ? null : Math.max(...years);
}

export function showsPillar2Years(account: AccountSnapshot): boolean {
  return account.kind === "cash" && account.category === "pillar2";
}
