import { useState } from "react";

import { formatAccountKeyLabel } from "../accountDisplay";
import { transactionKindLabel, useI18n } from "../i18n";
import { formatAmount, formatDate, formatMoney, formatPercent, formatPriceSource } from "../i18n/format";
import { incomingAliases, isValidIsin, normalizeIsin, successorChoices } from "../isinAlias";
import { todayLocalIso } from "../timezone";
import type { AccountSnapshot, FamilyMember, IsinAliasView, PositionDetail as Detail } from "../types";
import { Money } from "./Money";

export function PositionDetail({
  detail,
  baseCurrency,
  pendingTicker,
  pendingPrice,
  pendingAlias = false,
  aliases = [],
  portfolioIsins = [],
  accounts = [],
  members = [],
  onEdit,
  onDelete,
  onSaveTicker,
  onSavePrice,
  onClearPrice,
  onSaveAlias,
  onDeleteAlias,
  onBack,
}: {
  detail: Detail;
  baseCurrency: string;
  pendingTicker: boolean;
  pendingPrice: boolean;
  pendingAlias?: boolean;
  aliases?: IsinAliasView[];
  portfolioIsins?: string[];
  accounts?: AccountSnapshot[];
  members?: FamilyMember[];
  /** Without these, the detail is for reading only. */
  onEdit?: () => void;
  onDelete?: () => void;
  onSaveTicker?: (symbol: string, exchange: string, currency: string) => void;
  onSavePrice?: (price: string, currency: string, date: string) => void;
  onClearPrice?: () => void;
  onSaveAlias?: (toIsin: string, note: string) => void;
  onDeleteAlias?: (fromIsin: string) => void;
  onBack?: () => void;
}) {
  const { t, locale } = useI18n();
  const [ticker, setTicker] = useState(detail.ticker ?? "");
  const [exchange, setExchange] = useState(detail.listingExchange ?? "SW");
  const [listingCurrency, setListingCurrency] = useState(detail.listingCurrency ?? detail.nativeCurrency);
  const [tickerInvalid, setTickerInvalid] = useState(false);
  const [price, setPrice] = useState(detail.price ?? "");
  const [priceCurrency, setPriceCurrency] = useState(detail.nativeCurrency);
  // Editing an existing override keeps its date. A new manual price is dated today.
  const [priceDate, setPriceDate] = useState(
    detail.priceSource === "manual" && detail.priceDate ? detail.priceDate.slice(0, 10) : todayLocalIso(),
  );
  const [priceInvalid, setPriceInvalid] = useState(false);
  const [successor, setSuccessor] = useState("");
  const [aliasNote, setAliasNote] = useState("");
  const [aliasInvalid, setAliasInvalid] = useState(false);
  const isSecurity = detail.kind === "security";
  const isPriced = isSecurity || detail.kind === "crypto";
  const incoming = incomingAliases(aliases, detail.instrument);
  const choices = successorChoices(portfolioIsins, detail.instrument);
  const [aliasOpen, setAliasOpen] = useState(incoming.length > 0);

  return (
    <section className="space-y-5">
      {onBack ? (
        <button
          type="button"
          onClick={onBack}
          className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand"
        >
          {t("accountDrawer.back")}
        </button>
      ) : null}
      <div>
        <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
          {detail.kind === "manual" ? categoryLabel(t, detail.accountName) : detail.instrument}
        </p>
        <h3 className="font-serif text-2xl tracking-tight">{detail.name}</h3>
        <p className="mt-1 text-sm text-muted">
          {detail.kind === "manual"
            ? `${categoryLabel(t, detail.accountName)} · ${detail.nativeCurrency}`
            : `${formatAccountKeyLabel(accounts, detail.accountKey, detail.accountName, members, locale)} · ${detail.nativeCurrency}`}
        </p>
      </div>
      {detail.missingPrice ? (
        <p className="text-sm text-gold">
          {t("detail.missingPrice")} {onSaveTicker ? t("detail.missingPriceFix") : null}
        </p>
      ) : null}
      {detail.missingFx ? <p className="text-sm text-gold">{t("detail.missingFx")}</p> : null}
      {detail.figuresIncomplete ? (
        <p className="text-sm text-gold">
          <span className="font-semibold">{t("holdings.partial")}</span>
          {" · "}
          {t("holdings.partialHint")}
        </p>
      ) : null}
      <dl className="grid grid-cols-2 gap-3 text-sm">
        <Metric label={t("detail.quantity")} value={formatAmount(locale, detail.quantity, 0)} />
        {detail.avgCostNative === null ? null : (
          <Metric label={t("detail.avgCostNative")} value={detail.avgCostNative} money />
        )}
        <Metric label={t("detail.avgCostBase", { base: baseCurrency })} value={detail.avgCostBase} money />
        {detail.costBasisNative === null ? null : (
          <Metric label={t("detail.costNative")} value={detail.costBasisNative} money />
        )}
        <Metric label={t("detail.costBase", { base: baseCurrency })} value={detail.costBasisBase} money />
        <Metric
          label={t("detail.price")}
          value={detail.price === null ? null : `${formatMoney(locale, detail.price)} ${detail.nativeCurrency}`}
        />
        <Metric
          label={t("detail.priceDate")}
          value={detail.priceDate === null ? null : formatDate(locale, detail.priceDate.slice(0, 10))}
        />
        <Metric
          label={t("detail.priceSource")}
          value={detail.priceSource === null ? null : formatPriceSource(locale, detail.priceSource)}
        />
        <Metric
          label={t("detail.fx")}
          value={detail.fxRate === null ? null : `${detail.fxRate}${detail.fxPair ? ` ${detail.fxPair}` : ""}`}
        />
        <Metric label={t("detail.valueNative")} value={detail.marketValueNative} money />
        <Metric label={t("detail.valueBase", { base: baseCurrency })} value={detail.marketValueBase} money />
        <Metric label={t("detail.unrealized")} value={detail.unrealizedPnl} money signed />
        <Metric
          label={t("detail.unrealizedPct")}
          value={detail.unrealizedPnlPct === null ? null : formatPercent(locale, detail.unrealizedPnlPct)}
        />
        <Metric label={t("detail.realized")} value={detail.realizedPnl} money signed />
        <Metric label={t("detail.dividends")} value={detail.dividends} money />
        <Metric
          label={t("detail.weight")}
          value={detail.portfolioWeightPct === null ? null : formatPercent(locale, detail.portfolioWeightPct)}
        />
      </dl>
      {isSecurity && onSaveTicker ? (
        <form
          className="space-y-3 rounded-2xl border border-line bg-sand/40 p-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (!ticker.trim()) {
              setTickerInvalid(true);
              return;
            }
            setTickerInvalid(false);
            onSaveTicker(ticker.trim(), exchange.trim(), listingCurrency.trim());
          }}
        >
          <h4 className="font-serif text-lg tracking-tight">{t("detailTicker.title")}</h4>
          <p className="text-sm text-muted">{t("detailTicker.hint")}</p>
          <label className="block text-sm">
            <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailTicker.symbol")}</span>
            <input
              value={ticker}
              onChange={(event) => setTicker(event.target.value)}
              className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
            />
          </label>
          <div className="grid grid-cols-2 gap-3">
            <label className="block text-sm">
              <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailTicker.exchange")}</span>
              <input
                value={exchange}
                onChange={(event) => setExchange(event.target.value)}
                className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
              />
            </label>
            <label className="block text-sm">
              <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailTicker.currency")}</span>
              <input
                value={listingCurrency}
                onChange={(event) => setListingCurrency(event.target.value)}
                className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
              />
            </label>
          </div>
          {tickerInvalid ? <p className="text-sm text-clay">{t("detailTicker.invalid")}</p> : null}
          <button
            type="submit"
            disabled={pendingTicker}
            className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
          >
            {pendingTicker ? t("detailTicker.saving") : t("detailTicker.save")}
          </button>
        </form>
      ) : null}
      {isPriced && onSavePrice ? (
        <form
          className="space-y-3 rounded-2xl border border-line bg-sand/40 p-4"
          onSubmit={(event) => {
            event.preventDefault();
            if (!price.trim() || !priceCurrency.trim() || !priceDate.trim()) {
              setPriceInvalid(true);
              return;
            }
            setPriceInvalid(false);
            onSavePrice(price.trim(), priceCurrency.trim(), priceDate.trim());
          }}
        >
          <h4 className="font-serif text-lg tracking-tight">{t("detailPrice.title")}</h4>
          <p className="text-sm text-muted">{t("detailPrice.hint")}</p>
          {detail.priceSource === "manual" ? (
            <div className="rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold" role="status">
              <p>{t("detailPrice.overrideActive")}</p>
              {onClearPrice ? (
                <button
                  type="button"
                  disabled={pendingPrice}
                  onClick={onClearPrice}
                  className="mt-2 min-h-11 rounded-xl border border-gold px-3 py-2 text-sm font-semibold text-gold disabled:opacity-60"
                >
                  {t("detailPrice.clear")}
                </button>
              ) : null}
            </div>
          ) : null}
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <label className="block text-sm">
              <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailPrice.price")}</span>
              <input
                inputMode="decimal"
                value={price}
                onChange={(event) => setPrice(event.target.value)}
                className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
              />
            </label>
            <label className="block text-sm">
              <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailPrice.currency")}</span>
              <input
                value={priceCurrency}
                onChange={(event) => setPriceCurrency(event.target.value)}
                className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
              />
            </label>
            <label className="block text-sm">
              <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailPrice.date")}</span>
              <input
                type="date"
                value={priceDate}
                onChange={(event) => setPriceDate(event.target.value)}
                className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
              />
            </label>
          </div>
          {priceInvalid ? <p className="text-sm text-clay">{t("detailPrice.invalid")}</p> : null}
          <button
            type="submit"
            disabled={pendingPrice}
            className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
          >
            {pendingPrice ? t("detailPrice.saving") : t("detailPrice.save")}
          </button>
        </form>
      ) : null}
      {isSecurity && onSaveAlias ? (
        <section className="space-y-3 rounded-2xl border border-line bg-sand/40 p-4">
          <button
            type="button"
            className="flex w-full items-center justify-between text-left"
            onClick={() => setAliasOpen((open) => !open)}
          >
            <h4 className="font-serif text-lg tracking-tight">{t("detailAlias.title")}</h4>
            <span className="text-sm text-muted">{aliasOpen ? "−" : "+"}</span>
          </button>
          {aliasOpen ? (
            <div className="space-y-3">
              <p className="text-sm text-muted">{t("detailAlias.hint")}</p>
              <form
                className="space-y-3"
                onSubmit={(event) => {
                  event.preventDefault();
                  const next = normalizeIsin(successor);
                  if (!isValidIsin(next) || next === normalizeIsin(detail.instrument)) {
                    setAliasInvalid(true);
                    return;
                  }
                  setAliasInvalid(false);
                  onSaveAlias(next, aliasNote.trim());
                }}
              >
                <label className="block text-sm">
                  <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailAlias.successor")}</span>
                  <input
                    value={successor}
                    onChange={(event) => setSuccessor(event.target.value)}
                    list="isin-alias-successors"
                    className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
                  />
                  <datalist id="isin-alias-successors">
                    {choices.map((isin) => (
                      <option key={isin} value={isin} />
                    ))}
                  </datalist>
                </label>
                <label className="block text-sm">
                  <span className="text-xs uppercase tracking-[0.12em] text-muted">{t("detailAlias.note")}</span>
                  <input
                    value={aliasNote}
                    onChange={(event) => setAliasNote(event.target.value)}
                    className="mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
                  />
                </label>
                {aliasInvalid ? <p className="text-sm text-clay">{t("detailAlias.invalid")}</p> : null}
                <button
                  type="submit"
                  disabled={pendingAlias}
                  className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
                >
                  {pendingAlias ? t("detailAlias.saving") : t("detailAlias.save")}
                </button>
              </form>
              <div>
                <h5 className="text-sm font-semibold">{t("detailAlias.incoming")}</h5>
                {incoming.length === 0 ? (
                  <p className="mt-2 text-sm text-muted">{t("detailAlias.none")}</p>
                ) : (
                  <ul className="mt-2 space-y-2">
                    {incoming.map((alias) => (
                      <li key={alias.fromIsin} className="flex items-center justify-between gap-3 text-sm">
                        <span>
                          {alias.fromIsin}
                          {alias.note ? ` · ${alias.note}` : ""}
                        </span>
                        <button
                          type="button"
                          disabled={pendingAlias}
                          onClick={() => onDeleteAlias?.(alias.fromIsin)}
                          className="min-h-11 rounded-xl border border-clay px-3 py-2 text-sm font-semibold text-clay disabled:opacity-60"
                        >
                          {t("detailAlias.remove")}
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </div>
            </div>
          ) : null}
        </section>
      ) : null}
      {detail.editable && onEdit && onDelete ? (
        <div className="flex gap-2">
          <button type="button" onClick={onEdit} className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white">
            {t("detail.edit")}
          </button>
          <button type="button" onClick={onDelete} className="min-h-11 rounded-xl border border-clay px-3 py-2 text-sm font-semibold text-clay">
            {t("detail.delete")}
          </button>
        </div>
      ) : null}
      <div>
        <h4 className="font-serif text-lg tracking-tight">{t("detail.history")}</h4>
        {detail.transactions.length === 0 ? (
          <p className="mt-2 text-sm text-muted">{t("detail.historyEmpty")}</p>
        ) : (
          <>
          <div className="mt-3 space-y-2 sm:hidden">
            {detail.transactions.map((row, index) => (
              <article key={`${row.tradeDate}-${index}`} className="rounded-2xl border border-line px-3 py-3 text-sm">
                <div className="flex items-start justify-between gap-3">
                  <p className="font-medium">{formatDate(locale, row.tradeDate)}</p>
                  <p className="text-muted">{transactionKindLabel(locale, row.kind)}</p>
                </div>
                <p className="mt-2">
                  <Money value={row.amount} /> {row.currency}
                </p>
                <p className="mt-1 text-xs text-muted">
                  {t("detail.quantity")}: {row.quantity === null ? t("common.notAvailable") : formatAmount(locale, row.quantity, 0)}
                  {" · "}
                  {t("detail.price")}: <Money value={row.price} />
                  {" · "}
                  {t("detail.fees")}: <Money value={row.fees} />
                </p>
              </article>
            ))}
          </div>
          <div className="relative mt-3 hidden overflow-x-auto sm:block">
            <table className="w-full min-w-[480px] border-collapse text-left text-sm">
              <thead className="text-xs uppercase tracking-[0.12em] text-muted">
                <tr className="border-b border-line">
                  <th className="py-2 pr-3 font-semibold">{t("detail.date")}</th>
                  <th className="py-2 pr-3 font-semibold">{t("detail.kind")}</th>
                  <th className="py-2 pr-3 text-right font-semibold">{t("detail.quantity")}</th>
                  <th className="py-2 pr-3 text-right font-semibold">{t("detail.price")}</th>
                  <th className="py-2 pr-3 text-right font-semibold">{t("detail.fees")}</th>
                  <th className="py-2 text-right font-semibold">{t("detail.amount")}</th>
                </tr>
              </thead>
              <tbody>
                {detail.transactions.map((row, index) => (
                  <tr key={`${row.tradeDate}-${index}`} className="border-b border-line/70 last:border-0">
                    <td className="py-2 pr-3">{formatDate(locale, row.tradeDate)}</td>
                    <td className="py-2 pr-3">{transactionKindLabel(locale, row.kind)}</td>
                    <td className="py-2 pr-3 text-right">
                      {row.quantity === null ? t("common.notAvailable") : formatAmount(locale, row.quantity, 0)}
                    </td>
                    <td className="py-2 pr-3 text-right">
                      <Money value={row.price} />
                    </td>
                    <td className="py-2 pr-3 text-right">
                      <Money value={row.fees} />
                    </td>
                    <td className="py-2 text-right">
                      <Money value={row.amount} /> {row.currency}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          </>
        )}
      </div>
    </section>
  );
}

function Metric({
  label,
  value,
  money = false,
  signed = false,
}: {
  label: string;
  value: string | null;
  money?: boolean;
  signed?: boolean;
}) {
  const { t } = useI18n();
  return (
    <div className="rounded-xl bg-sand/50 px-3 py-2">
      <dt className="text-xs uppercase tracking-[0.12em] text-muted">{label}</dt>
      <dd className="mt-1 font-medium">
        {value === null ? t("common.notAvailable") : money ? <Money value={value} signed={signed} /> : value}
      </dd>
    </div>
  );
}

function categoryLabel(
  t: (
    key:
      | "manage.categoryPillar2"
      | "manage.categoryRealEstate"
      | "manage.categoryOther"
      | "manage.categoryMortgage"
      | "manage.categoryDebt",
  ) => string,
  category: string,
): string {
  if (category === "pillar2") {
    return t("manage.categoryPillar2");
  }
  if (category === "real_estate") {
    return t("manage.categoryRealEstate");
  }
  if (category === "mortgage") {
    return t("manage.categoryMortgage");
  }
  if (category === "debt") {
    return t("manage.categoryDebt");
  }
  return t("manage.categoryOther");
}
