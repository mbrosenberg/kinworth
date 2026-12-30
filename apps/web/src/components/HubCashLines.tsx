import { useId, useState, type ReactNode } from "react";

import { useI18n } from "../i18n";
import { formatMoney } from "../i18n/format";
import type { AccountSnapshot } from "../types";
import { displayAmount, isAmount, isCurrencyCode, liveConversion, normalizeAmount } from "./hubFormat";
import { HUB_INPUT, HUB_PILL_BUTTON, IconButton, SaveButton, TrashIcon } from "./HubParts";

const SUGGESTED_CURRENCIES = ["CHF", "EUR", "USD", "GBP"];

interface ShownLine {
  currency: string;
  amount: string;
  stored: boolean;
}

/**
 * Cash of one bank account or depot, one editable row per currency.
 * `actions` are extra buttons placed beside the add-currency button.
 */
export function HubCashLines({
  account,
  rates,
  pending,
  onSaveCash,
  actions = null,
}: {
  account: AccountSnapshot;
  rates: Record<string, number>;
  pending: boolean;
  onSaveCash: (accountKey: string, currency: string, amount: string) => void;
  actions?: ReactNode;
}) {
  const { t } = useI18n();
  const [adding, setAdding] = useState(false);
  const lines = shownLines(account);

  return (
    <div className="space-y-2">
      {lines.length > 0 ? (
        <ul className="space-y-2">
          {lines.map((line) => (
            <CashLineRow
              key={`${line.currency}:${line.amount}`}
              line={line}
              rates={rates}
              pending={pending}
              onSave={(amount) => onSaveCash(account.key, line.currency, amount)}
            />
          ))}
        </ul>
      ) : null}
      {adding ? (
        <AddCurrencyForm
          taken={lines.filter((line) => line.stored).map((line) => line.currency)}
          pending={pending}
          onSave={(currency, amount) => {
            onSaveCash(account.key, currency, amount);
            setAdding(false);
          }}
          onCancel={() => setAdding(false)}
        />
      ) : null}
      <div className="flex flex-wrap items-center gap-2">
        {adding ? null : (
          <button type="button" onClick={() => setAdding(true)} className={HUB_PILL_BUTTON}>
            {t("hub.addCurrency")}
          </button>
        )}
        {actions}
      </div>
    </div>
  );
}

/** A bank account without any balance still shows a CHF row, so the first balance is one step. */
function shownLines(account: AccountSnapshot): ShownLine[] {
  if (account.cashLines.length > 0) {
    return account.cashLines.map((line) => ({
      currency: line.currency,
      amount: line.amount,
      stored: true,
    }));
  }
  if (account.kind === "cash") {
    return [{ currency: "CHF", amount: "0", stored: false }];
  }
  return [];
}

function CashLineRow({
  line,
  rates,
  pending,
  onSave,
}: {
  line: ShownLine;
  rates: Record<string, number>;
  pending: boolean;
  onSave: (amount: string) => void;
}) {
  const { t, locale } = useI18n();
  const [amount, setAmount] = useState(displayAmount(line.amount));
  const [invalid, setInvalid] = useState(false);
  const converted = line.currency === "CHF" ? null : liveConversion(amount, line.currency, rates);

  return (
    <li>
      <form
        className="flex items-center gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (!isAmount(amount)) {
            setInvalid(true);
            return;
          }
          onSave(normalizeAmount(amount));
        }}
      >
        <span className="w-10 shrink-0 text-sm font-semibold">{line.currency}</span>
        <input
          inputMode="decimal"
          autoComplete="off"
          value={amount}
          onChange={(event) => {
            setAmount(event.target.value);
            setInvalid(false);
          }}
          aria-label={`${t("cash.amountLabel")} ${line.currency}`}
          className={`${HUB_INPUT} flex-1 text-right`}
        />
        <SaveButton label={t("hub.saveBalance", { currency: line.currency })} disabled={pending} />
        {line.stored ? (
          <IconButton
            label={t("hub.removeCurrency", { currency: line.currency })}
            danger
            disabled={pending}
            onClick={() => onSave("0")}
          >
            <TrashIcon />
          </IconButton>
        ) : (
          <span aria-hidden="true" className="min-w-11 shrink-0" />
        )}
      </form>
      {invalid ? <p className="mt-1 pl-12 text-xs text-clay">{t("hub.amountInvalid")}</p> : null}
      {line.currency === "CHF" ? null : (
        <p className="mt-1 pl-12 text-xs text-muted">
          {converted === null
            ? t("hub.missingFx")
            : t("hub.converted", { amount: formatMoney(locale, converted) })}
        </p>
      )}
    </li>
  );
}

function AddCurrencyForm({
  taken,
  pending,
  onSave,
  onCancel,
}: {
  taken: string[];
  pending: boolean;
  onSave: (currency: string, amount: string) => void;
  onCancel: () => void;
}) {
  const { t } = useI18n();
  const suggestionsId = useId();
  const [currency, setCurrency] = useState("");
  const [amount, setAmount] = useState("");
  const [invalid, setInvalid] = useState(false);

  return (
    <form
      className="rounded-xl border border-dashed border-line p-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (!isCurrencyCode(currency) || !isAmount(amount)) {
          setInvalid(true);
          return;
        }
        onSave(currency.trim().toUpperCase(), normalizeAmount(amount));
      }}
    >
      <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("hub.addCurrencyTitle")}</p>
      <div className="mt-2 flex items-center gap-2">
        <input
          value={currency}
          maxLength={3}
          autoComplete="off"
          autoCapitalize="characters"
          list={suggestionsId}
          placeholder={t("hub.currencyPlaceholder")}
          aria-label={t("hub.currencyCode")}
          onChange={(event) => {
            setCurrency(event.target.value.toUpperCase());
            setInvalid(false);
          }}
          className={`${HUB_INPUT} w-20 uppercase`}
        />
        <datalist id={suggestionsId}>
          {SUGGESTED_CURRENCIES.filter((code) => !taken.includes(code)).map((code) => (
            <option key={code} value={code} />
          ))}
        </datalist>
        <input
          inputMode="decimal"
          autoComplete="off"
          value={amount}
          placeholder={t("hub.amountPlaceholder")}
          aria-label={t("cash.amountLabel")}
          onChange={(event) => {
            setAmount(event.target.value);
            setInvalid(false);
          }}
          className={`${HUB_INPUT} flex-1 text-right`}
        />
        <SaveButton label={t("hub.save")} disabled={pending} />
        <IconButton label={t("hub.cancel")} onClick={onCancel}>
          ×
        </IconButton>
      </div>
      {invalid ? <p className="mt-2 text-xs text-clay">{t("hub.cashInvalid")}</p> : null}
    </form>
  );
}
