import { useId, useState, type ReactNode } from "react";

import { memberLabel, useI18n, walletLabel } from "../i18n";
import { formatAmount, formatDate, formatMoney } from "../i18n/format";
import { todayLocalIso } from "../timezone";
import type { AccountSnapshot, CreateCoinResult, CryptoInput, CryptoRow, FamilyMember } from "../types";
import { displayAmount, isCurrencyCode, isPositiveAmount, normalizeAmount } from "./hubFormat";
import {
  HUB_INPUT,
  HUB_PILL_BUTTON,
  HUB_PRIMARY_BUTTON,
  HUB_SECONDARY_BUTTON,
  IconButton,
  TrashIcon,
} from "./HubParts";

/** Currency a new coin's cost is entered in. The ledger reports in CHF. */
export const DEFAULT_COST_CURRENCY = "CHF";

/** Coins of one crypto wallet, with inline add, edit, delete, and a manual price per coin. */
export function HubCryptoWallet({
  account,
  coins,
  wallets,
  members,
  pending,
  onCreateCoin,
  onUpdateCoin,
  onDeleteCoin,
  onSaveCoinPrice,
  onClearCoinPrice,
}: {
  account: AccountSnapshot;
  coins: CryptoRow[];
  /** Every crypto wallet, so a coin can be moved from this one into another. */
  wallets: AccountSnapshot[];
  members: FamilyMember[];
  pending: boolean;
  onCreateCoin: (input: CryptoInput) => CreateCoinResult;
  onUpdateCoin: (id: number, input: CryptoInput) => void;
  onDeleteCoin: (id: number) => void;
  onSaveCoinPrice: (symbol: string, price: string, currency: string, date: string) => void;
  onClearCoinPrice: (symbol: string) => void;
}) {
  const { t } = useI18n();
  const [adding, setAdding] = useState(false);
  const [editingId, setEditingId] = useState<number | null>(null);

  return (
    <div className="space-y-2">
      {coins.length === 0 ? (
        <p className="text-sm text-muted">{t("hub.noCoins")}</p>
      ) : (
        <ul className="divide-y divide-line/70 rounded-xl border border-line">
          {coins.map((coin) => (
            <li key={coin.id} className="px-3 py-2">
              {editingId === coin.id ? (
                <div className="space-y-3">
                  <CoinForm
                    title={t("hub.editCoinTitle", { symbol: coin.symbol })}
                    initial={coinFields(coin, account.key)}
                    wallets={wallets}
                    members={members}
                    pending={pending}
                    onCancel={() => setEditingId(null)}
                    onSubmit={(fields) => {
                      onUpdateCoin(coin.id, toInput(fields));
                      setEditingId(null);
                    }}
                  />
                  <ManualPriceForm
                    coin={coin}
                    pending={pending}
                    onSave={onSaveCoinPrice}
                    onClear={onClearCoinPrice}
                  />
                </div>
              ) : (
                <CoinRow
                  coin={coin}
                  pending={pending}
                  onEdit={() => {
                    setEditingId(coin.id);
                    setAdding(false);
                  }}
                  onDelete={() => onDeleteCoin(coin.id)}
                />
              )}
            </li>
          ))}
        </ul>
      )}
      {adding ? (
        <CoinForm
          title={t("hub.addCoinTitle")}
          initial={newCoinFields(account.key)}
          pending={pending}
          onCancel={() => setAdding(false)}
          onSubmit={async (fields) => {
            const created = await onCreateCoin(toInput(fields));
            if (created !== false) {
              setAdding(false);
            }
          }}
        />
      ) : (
        <button
          type="button"
          onClick={() => {
            setAdding(true);
            setEditingId(null);
          }}
          className={HUB_PILL_BUTTON}
        >
          {t("hub.addCoin")}
        </button>
      )}
    </div>
  );
}

function CoinRow({
  coin,
  pending,
  onEdit,
  onDelete,
}: {
  coin: CryptoRow;
  pending: boolean;
  onEdit: () => void;
  onDelete: () => void;
}) {
  const { t, locale } = useI18n();
  return (
    <div className="flex flex-wrap items-center justify-between gap-2">
      <div className="min-w-0">
        <p className="font-semibold">
          {coin.symbol} <span className="font-normal text-muted">{coin.name}</span>
        </p>
        <p className="text-xs text-muted">
          {formatAmount(locale, coin.quantity, 0)} {coin.symbol}
        </p>
      </div>
      <div className="ml-auto flex items-center gap-2">
        <p className={`text-sm font-semibold ${coin.marketValue === null ? "text-gold" : ""}`}>
          {coin.marketValue === null
            ? t("hub.coinPriceMissing")
            : t("hub.total", { amount: formatMoney(locale, coin.marketValue) })}
        </p>
        <IconButton label={t("hub.editCoin", { symbol: coin.symbol })} onClick={onEdit}>
          ✎
        </IconButton>
        <IconButton label={t("hub.deleteCoin", { symbol: coin.symbol })} danger disabled={pending} onClick={onDelete}>
          <TrashIcon />
        </IconButton>
      </div>
    </div>
  );
}

export interface CoinFields {
  symbol: string;
  name: string;
  quantity: string;
  avgBuyPrice: string;
  costCurrency: string;
  /** Key of the wallet account that holds the coin. */
  accountKey: string;
}

/** An empty coin for the wallet `accountKey`, with its cost in CHF. */
export function newCoinFields(accountKey: string): CoinFields {
  return {
    symbol: "",
    name: "",
    quantity: "",
    avgBuyPrice: "",
    costCurrency: DEFAULT_COST_CURRENCY,
    accountKey,
  };
}

function coinFields(coin: CryptoRow, accountKey: string): CoinFields {
  return {
    symbol: coin.symbol,
    name: coin.name,
    quantity: displayAmount(coin.quantity),
    avgBuyPrice: coin.avgBuyPrice === null ? "" : displayAmount(coin.avgBuyPrice),
    costCurrency: coin.costCurrency ?? DEFAULT_COST_CURRENCY,
    accountKey,
  };
}

/** The wallet supplies institution and owner, so a coin only names itself, its amounts, and its wallet. */
function toInput(fields: CoinFields): CryptoInput {
  const hasCost = fields.avgBuyPrice.trim().length > 0;
  return {
    symbol: fields.symbol.trim().toUpperCase(),
    name: fields.name.trim() || null,
    quantity: normalizeAmount(fields.quantity),
    avgBuyPrice: hasCost ? normalizeAmount(fields.avgBuyPrice) : null,
    costCurrency: hasCost ? fields.costCurrency.trim().toUpperCase() || DEFAULT_COST_CURRENCY : null,
    accountKey: fields.accountKey,
  };
}

/**
 * Fields of one coin. With more than one wallet in `wallets`, the form also
 * offers the wallet, so an existing coin can be moved.
 */
export function CoinForm({
  title,
  initial,
  wallets = [],
  members = [],
  pending,
  onSubmit,
  onCancel,
}: {
  title: string;
  initial: CoinFields;
  wallets?: AccountSnapshot[];
  members?: FamilyMember[];
  pending: boolean;
  /** May return a promise. The form does not wait for it. */
  onSubmit: (fields: CoinFields) => unknown;
  onCancel: () => void;
}) {
  const { t, locale } = useI18n();
  const [fields, setFields] = useState<CoinFields>(initial);
  const [invalid, setInvalid] = useState(false);

  function change(patch: Partial<CoinFields>) {
    setFields((current) => ({ ...current, ...patch }));
    setInvalid(false);
  }

  return (
    <form
      className="grid grid-cols-2 gap-2 rounded-xl border border-dashed border-line p-3"
      onSubmit={(event) => {
        event.preventDefault();
        const costOk =
          fields.avgBuyPrice.trim().length === 0 ||
          (isPositiveAmount(fields.avgBuyPrice) && isCurrencyCode(fields.costCurrency || DEFAULT_COST_CURRENCY));
        if (!fields.symbol.trim() || !isPositiveAmount(fields.quantity) || !costOk) {
          setInvalid(true);
          return;
        }
        void onSubmit(fields);
      }}
    >
      <p className="col-span-2 text-xs font-semibold uppercase tracking-[0.14em] text-muted">{title}</p>
      <Field label={t("hub.coinSymbol")}>
        {(id) => (
          <input
            id={id}
            value={fields.symbol}
            maxLength={12}
            autoComplete="off"
            autoCapitalize="characters"
            placeholder={t("hub.coinSymbolPlaceholder")}
            onChange={(event) => change({ symbol: event.target.value.toUpperCase() })}
            className={`${HUB_INPUT} w-full uppercase`}
          />
        )}
      </Field>
      <Field label={t("hub.coinName")}>
        {(id) => (
          <input
            id={id}
            value={fields.name}
            autoComplete="off"
            onChange={(event) => change({ name: event.target.value })}
            className={`${HUB_INPUT} w-full`}
          />
        )}
      </Field>
      <Field label={t("hub.coinQuantity")} wide>
        {(id) => (
          <input
            id={id}
            inputMode="decimal"
            autoComplete="off"
            value={fields.quantity}
            onChange={(event) => change({ quantity: event.target.value })}
            className={`${HUB_INPUT} w-full`}
          />
        )}
      </Field>
      <Field label={t("hub.coinAvgBuy")}>
        {(id) => (
          <input
            id={id}
            inputMode="decimal"
            autoComplete="off"
            value={fields.avgBuyPrice}
            onChange={(event) => change({ avgBuyPrice: event.target.value })}
            className={`${HUB_INPUT} w-full`}
          />
        )}
      </Field>
      <Field label={t("hub.coinCostCurrency")}>
        {(id) => (
          <input
            id={id}
            value={fields.costCurrency}
            maxLength={3}
            autoComplete="off"
            autoCapitalize="characters"
            placeholder={DEFAULT_COST_CURRENCY}
            onChange={(event) => change({ costCurrency: event.target.value.toUpperCase() })}
            className={`${HUB_INPUT} w-full uppercase`}
          />
        )}
      </Field>
      {wallets.length > 1 ? (
        <Field label={t("hub.coinWallet")} wide>
          {(id) => (
            <select
              id={id}
              value={fields.accountKey}
              onChange={(event) => change({ accountKey: event.target.value })}
              className={`${HUB_INPUT} w-full`}
            >
              {wallets.map((wallet) => {
                const owner = members.find((member) => member.id === wallet.ownerId);
                const parts = [
                  wallet.institution?.trim() || null,
                  walletLabel(locale, wallet.name),
                  owner ? memberLabel(locale, owner.name) : null,
                ].filter((part): part is string => part !== null);
                return (
                  <option key={wallet.key} value={wallet.key}>
                    {parts.join(" · ")}
                  </option>
                );
              })}
            </select>
          )}
        </Field>
      ) : null}
      {invalid ? <p className="col-span-2 text-xs text-clay">{t("hub.coinInvalid")}</p> : null}
      <div className="col-span-2 flex flex-wrap gap-2">
        <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
          {t("hub.saveCoin")}
        </button>
        <button type="button" onClick={onCancel} className={HUB_SECONDARY_BUTTON}>
          {t("hub.cancel")}
        </button>
      </div>
    </form>
  );
}

/**
 * A labelled form field. The label sits beside the control instead of around
 * it, so the options of a select do not become part of the label.
 */
function Field({
  label,
  wide = false,
  children,
}: {
  label: string;
  wide?: boolean;
  children: (id: string) => ReactNode;
}) {
  const id = useId();
  return (
    <div className={`min-w-0 ${wide ? "col-span-2" : ""}`}>
      <label htmlFor={id} className="mb-1 block text-xs text-muted">
        {label}
      </label>
      {children(id)}
    </div>
  );
}

/**
 * Stores or clears the manual price of the coin's symbol. Every wallet that
 * holds the symbol uses it, and a market refresh leaves it alone until it is cleared.
 */
export function ManualPriceForm({
  coin,
  pending,
  onSave,
  onClear,
}: {
  coin: CryptoRow;
  pending: boolean;
  onSave: (symbol: string, price: string, currency: string, date: string) => void;
  onClear: (symbol: string) => void;
}) {
  const { t, locale } = useI18n();
  const overridden = coin.priceSource === "manual";
  const [price, setPrice] = useState(overridden && coin.price !== null ? displayAmount(coin.price) : "");
  const [currency, setCurrency] = useState(coin.priceCurrency ?? DEFAULT_COST_CURRENCY);
  // Editing an existing override keeps its date. A new manual price is dated today.
  const [date, setDate] = useState(() =>
    overridden && coin.priceAsOf ? coin.priceAsOf.slice(0, 10) : todayLocalIso(),
  );
  const [invalid, setInvalid] = useState(false);

  return (
    <details className="rounded-xl border border-line p-3" open={overridden}>
      <summary className="cursor-pointer text-sm font-semibold">{t("detailPrice.title")}</summary>
      <p className="mt-2 text-xs text-muted">{t("detailPrice.hint")}</p>
      {coin.price !== null && coin.priceCurrency !== null && coin.priceAsOf !== null ? (
        <p className="mt-1 text-xs text-muted">
          {t("hub.coinPrice", {
            price: formatMoney(locale, coin.price),
            currency: coin.priceCurrency,
            date: formatDate(locale, coin.priceAsOf),
          })}
        </p>
      ) : null}
      {overridden ? (
        <div className="mt-2 rounded-xl bg-gold-soft px-3 py-2 text-xs text-gold" role="status">
          <p>{t("detailPrice.overrideActive")}</p>
          <button
            type="button"
            disabled={pending}
            onClick={() => onClear(coin.symbol)}
            className="mt-2 min-h-11 rounded-xl border border-gold px-3 py-2 text-sm font-semibold text-gold disabled:opacity-60"
          >
            {t("detailPrice.clear")}
          </button>
        </div>
      ) : null}
      <form
        className="mt-2 grid grid-cols-2 gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          if (!isPositiveAmount(price) || !isCurrencyCode(currency) || !/^\d{4}-\d{2}-\d{2}$/.test(date)) {
            setInvalid(true);
            return;
          }
          onSave(coin.symbol, normalizeAmount(price), currency.trim().toUpperCase(), date);
        }}
      >
        <Field label={t("detailPrice.price")}>
          {(id) => (
            <input
              id={id}
              inputMode="decimal"
              autoComplete="off"
              value={price}
              onChange={(event) => {
                setPrice(event.target.value);
                setInvalid(false);
              }}
              className={`${HUB_INPUT} w-full`}
            />
          )}
        </Field>
        <Field label={t("detailPrice.currency")}>
          {(id) => (
            <input
              id={id}
              value={currency}
              maxLength={3}
              autoComplete="off"
              autoCapitalize="characters"
              onChange={(event) => {
                setCurrency(event.target.value.toUpperCase());
                setInvalid(false);
              }}
              className={`${HUB_INPUT} w-full uppercase`}
            />
          )}
        </Field>
        <Field label={t("detailPrice.date")} wide>
          {(id) => (
            <input
              id={id}
              type="date"
              value={date}
              onChange={(event) => {
                setDate(event.target.value);
                setInvalid(false);
              }}
              className={`${HUB_INPUT} w-full`}
            />
          )}
        </Field>
        {invalid ? <p className="col-span-2 text-xs text-clay">{t("detailPrice.invalid")}</p> : null}
        <button type="submit" disabled={pending} className={`${HUB_SECONDARY_BUTTON} col-span-2 border-pine text-pine`}>
          {t("detailPrice.save")}
        </button>
      </form>
    </details>
  );
}
