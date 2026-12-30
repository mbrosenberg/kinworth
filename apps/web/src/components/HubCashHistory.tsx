import { useState } from "react";

import { useI18n } from "../i18n";
import { formatDate, formatMoney } from "../i18n/format";
import type { AccountSnapshot, CashEntry } from "../types";
import { isAmount, isCurrencyCode, normalizeAmount } from "./hubFormat";
import { HUB_INPUT, HUB_PRIMARY_BUTTON, IconButton, TrashIcon } from "./HubParts";

/**
 * Dated balances of one account, newest first.
 *
 * The balance fields above change the amount from today on. This form fills in
 * the past, so the wealth chart is complete from the first day.
 */
export function HubCashHistory({
  account,
  pending,
  onSave,
  onDelete,
}: {
  account: AccountSnapshot;
  pending: boolean;
  onSave: (accountKey: string, entry: CashEntry) => void;
  onDelete: (accountKey: string, entry: CashEntry) => void;
}) {
  const { t, locale } = useI18n();
  const [validFrom, setValidFrom] = useState("");
  const [currency, setCurrency] = useState("CHF");
  const [amount, setAmount] = useState("");
  const [invalid, setInvalid] = useState(false);
  const entries = [...(account.cashHistory ?? [])].sort(
    (left, right) => right.validFrom.localeCompare(left.validFrom) || left.currency.localeCompare(right.currency),
  );

  return (
    <details>
      <summary className="flex min-h-11 cursor-pointer items-center text-sm font-semibold">
        {t("hub.cashHistory")}
        <span className="ml-2 font-normal text-muted">{entries.length}</span>
      </summary>
      <p className="text-xs text-muted">{t("hub.cashHistoryHint")}</p>
      <ul className="mt-2 space-y-1.5">
        {entries.map((entry) => (
          <li key={`${entry.currency}-${entry.validFrom}`} className="flex items-center gap-2">
            <p className="min-w-0 flex-1 text-sm">
              {t("hub.cashHistoryRow", {
                date: formatDate(locale, entry.validFrom),
                currency: entry.currency,
                amount: formatMoney(locale, entry.amount),
              })}
            </p>
            <IconButton
              label={t("hub.cashHistoryDelete", { date: formatDate(locale, entry.validFrom) })}
              danger
              disabled={pending}
              onClick={() => onDelete(account.key, entry)}
            >
              <TrashIcon />
            </IconButton>
          </li>
        ))}
      </ul>
      <form
        className="mt-2 flex flex-wrap items-end gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (!isPastDate(validFrom) || !isCurrencyCode(currency) || !isAmount(amount)) {
            setInvalid(true);
            return;
          }
          onSave(account.key, {
            validFrom,
            currency: currency.trim().toUpperCase(),
            amount: normalizeAmount(amount),
          });
          setAmount("");
          setInvalid(false);
        }}
      >
        <label className="grid gap-1 text-xs text-muted">
          {t("hub.cashHistoryDate")}
          <input
            type="date"
            value={validFrom}
            onChange={(event) => setValidFrom(event.target.value)}
            className={HUB_INPUT}
          />
        </label>
        <label className="grid gap-1 text-xs text-muted">
          {t("hub.currencyCode")}
          <input
            value={currency}
            maxLength={3}
            autoComplete="off"
            autoCapitalize="characters"
            onChange={(event) => setCurrency(event.target.value.toUpperCase())}
            className={`${HUB_INPUT} w-20 uppercase`}
          />
        </label>
        <label className="grid min-w-32 flex-1 gap-1 text-xs text-muted">
          {t("cash.amountLabel")}
          <input
            inputMode="decimal"
            autoComplete="off"
            value={amount}
            onChange={(event) => setAmount(event.target.value)}
            className={`${HUB_INPUT} text-right`}
          />
        </label>
        <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
          {t("hub.save")}
        </button>
      </form>
      {invalid ? <p className="mt-1 text-sm text-clay">{t("hub.cashHistoryInvalid")}</p> : null}
    </details>
  );
}

/** The browser's day can be ahead of the server's, which has the final say. */
function isPastDate(value: string): boolean {
  const now = new Date();
  const month = String(now.getMonth() + 1).padStart(2, "0");
  const day = String(now.getDate()).padStart(2, "0");
  return /^\d{4}-\d{2}-\d{2}$/.test(value) && value >= "1970-01-01" && value <= `${now.getFullYear()}-${month}-${day}`;
}
