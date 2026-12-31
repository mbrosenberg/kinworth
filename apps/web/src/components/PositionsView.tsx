import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import { accountPillarBadge, formatAccountKeyLabel } from "../accountDisplay";
import { useI18n } from "../i18n";
import { formatDate, formatMoney, formatPercent, formatPriceSource } from "../i18n/format";
import {
  openHoldings,
  performanceOf,
  type OpenHoldingRow,
} from "../pillars";
import type { Dashboard, PositionDetail as Detail } from "../types";
import { Money } from "./Money";

type GroupId = "equity" | "bonds" | "cash";

export function PositionsView({
  dashboard,
  detail,
  expandedId,
  accountKey = null,
  onBack,
  onExpand,
  detailPanel,
}: {
  dashboard: Dashboard;
  detail: Detail | null;
  expandedId: string | null;
  accountKey?: string | null;
  onBack: () => void;
  onExpand: (row: OpenHoldingRow | null) => void;
  detailPanel: ReactNode;
}) {
  const { t, locale } = useI18n();
  const [query, setQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const searchRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (searchOpen) {
      searchRef.current?.focus();
    }
  }, [searchOpen]);
  const [openGroups, setOpenGroups] = useState<Record<GroupId, boolean>>({
    equity: true,
    bonds: true,
    cash: true,
  });
  const rows = useMemo(() => {
    const holdings = openHoldings(dashboard);
    return accountKey ? holdings.filter((row) => row.accountKey === accountKey) : holdings;
  }, [accountKey, dashboard]);
  const scopedAccount = accountKey
    ? dashboard.accounts.find((account) => account.key === accountKey) ?? null
    : null;
  const visible = useMemo(() => {
    const needle = query.trim().toLowerCase();
    if (!needle) {
      return rows;
    }
    return rows.filter((row) =>
      `${row.name} ${row.instrument} ${row.ticker ?? ""} ${row.accountName}`.toLowerCase().includes(needle),
    );
  }, [query, rows]);
  const total = sum(visible.map((row) => row.marketValue));
  const pnl = sum(visible.map((row) => row.unrealizedPnl));
  const cost = sum(visible.map((row) => row.costBasis));
  const perf = performanceOf(pnl, cost);
  const missing = visible.filter((row) => row.missingPrice);
  const groups: { id: GroupId; label: string; rows: OpenHoldingRow[] }[] = [
    { id: "equity", label: t("wealthHome.groupEquity"), rows: visible.filter((row) => groupOf(row) === "equity") },
    { id: "bonds", label: t("wealthHome.groupBonds"), rows: visible.filter((row) => groupOf(row) === "bonds") },
    { id: "cash", label: t("wealthHome.groupCash"), rows: visible.filter((row) => groupOf(row) === "cash") },
  ];

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div className="flex items-start justify-between gap-3">
        <div>
          <button type="button" onClick={onBack} className="text-sm font-semibold text-muted hover:text-ink">
            ← {t("wealthHome.positionsBack")}
          </button>
          <h1 className="mt-2 font-serif text-3xl tracking-tight">{t("positions.title")}</h1>
          <p className="mt-1 text-sm text-muted">
            {scopedAccount
              ? formatAccountKeyLabel(dashboard.accounts, scopedAccount.key, scopedAccount.name, dashboard.familyMembers, locale)
              : t("wealthHome.positionsSubtitle")}
          </p>
        </div>
        <button
          type="button"
          onClick={() => setSearchOpen((value) => !value)}
          className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
        >
          {t("wealthHome.search")}
        </button>
      </div>
      {searchOpen ? (
        <input
          ref={searchRef}
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder={t("positions.searchPlaceholder")}
          aria-label={t("positions.search")}
          className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm"
        />
      ) : null}
      <section className="rounded-[22px] border border-line bg-card p-4 sm:p-5">
        <div className="grid gap-4 md:grid-cols-[1fr_1fr_auto] md:items-end">
          <div>
            <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">{t("wealthHome.totalPositions")}</p>
            <p className="mt-2 font-serif text-3xl tracking-tight">
              <Money value={total} whole withCurrency />
            </p>
          </div>
          <div>
            <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">{t("wealthHome.gainLoss")}</p>
            <p className="mt-2 font-serif text-3xl tracking-tight text-pine">
              <Money value={pnl} whole signed withCurrency />
            </p>
            <p className="text-sm text-muted">
              {perf === null ? t("common.notAvailable") : t("wealthHome.sinceBuy", { value: formatPercent(locale, perf) })}
            </p>
          </div>
          {missing.length > 0 ? (
            <p className="rounded-full bg-gold-soft px-3 py-1 text-xs font-semibold text-gold">
              {missing.length === 1
                ? t("wealthHome.missingQuote", { count: "1", name: missing[0]?.name ?? "" })
                : t("wealthHome.missingQuotes", { count: String(missing.length) })}
            </p>
          ) : null}
        </div>
      </section>
      <section className="rounded-[22px] border border-line bg-card p-2 sm:p-3">
        {groups
          .filter((group) => group.rows.length > 0)
          .map((group) => {
            const groupTotal = sum(group.rows.map((row) => row.marketValue));
            const open = openGroups[group.id];
            return (
              <div key={group.id} className="border-b border-line/60 last:border-b-0">
                <button
                  type="button"
                  aria-expanded={open}
                  onClick={() => setOpenGroups((current) => ({ ...current, [group.id]: !current[group.id] }))}
                  className="flex min-h-14 w-full items-center justify-between gap-3 px-3 py-3 text-left"
                >
                  <span className="font-semibold">
                    {open ? "▾" : "›"} {group.label}{" "}
                    <span className="text-sm font-normal text-muted">
                      {group.rows.length === 1
                        ? t("wealthHome.groupCountOne")
                        : t("wealthHome.groupCount", { count: String(group.rows.length) })}
                    </span>
                  </span>
                  <span className="font-semibold">
                    <Money value={groupTotal} whole withCurrency />
                  </span>
                </button>
                {open
                  ? group.rows.map((row) => {
                      const expanded = expandedId === row.id;
                      const rowPerf = performanceOf(row.unrealizedPnl, row.costBasis);
                      return (
                        <div key={row.id} className="px-3 pb-3">
                          <button
                            type="button"
                            aria-expanded={expanded}
                            onClick={() => onExpand(expanded ? null : row)}
                            className="flex min-h-14 w-full items-center gap-3 rounded-2xl px-2 py-2 text-left hover:bg-sand/50"
                          >
                            <span className="text-muted" aria-hidden="true">
                              {expanded ? "▾" : "›"}
                            </span>
                            <span className="min-w-0 flex-1">
                              <span className="flex flex-wrap items-center gap-2">
                                <span className="font-semibold">{row.name}</span>
                                {row.missingPrice ? (
                                  <span className="rounded-full bg-gold-soft px-2 py-0.5 text-[10px] font-semibold text-gold">
                                    {t("wealthHome.missingQuote", { count: "1", name: "" }).replace(" · ", "")}
                                  </span>
                                ) : null}
                              </span>
                              <span className="block text-sm text-muted">
                                {formatAccountKeyLabel(dashboard.accounts, row.accountKey, row.accountName, dashboard.familyMembers, locale)}
                                {dashboard.accounts.find((account) => account.key === row.accountKey)
                                  ? ` · ${accountPillarBadge(dashboard.accounts.find((account) => account.key === row.accountKey)!, locale)}`
                                  : ""}
                              </span>
                            </span>
                            <span className="text-right">
                              <span className="block font-semibold">
                                <Money value={row.marketValue} whole withCurrency />
                              </span>
                              <span className={`block text-xs ${rowPerf?.startsWith("-") ? "text-clay" : "text-pine"}`}>
                                {rowPerf === null ? t("common.notAvailable") : formatPercent(locale, rowPerf)}
                              </span>
                            </span>
                          </button>
                          {expanded ? (
                            <div className="mt-2 rounded-2xl bg-sand/40 p-4">
                              {detail && detail.instrument === detailInstrument(row) ? (
                                detailPanel
                              ) : (
                                <PositionFacts row={row} detail={null} />
                              )}
                            </div>
                          ) : null}
                        </div>
                      );
                    })
                  : null}
              </div>
            );
          })}
      </section>
    </div>
  );
}

function PositionFacts({ row, detail }: { row: OpenHoldingRow; detail: Detail | null }) {
  const { t, locale } = useI18n();
  const costPrice =
    row.costBasis && row.quantity && Number(row.quantity) !== 0
      ? String(Number(row.costBasis) / Number(row.quantity))
      : null;
  return (
    <dl className="grid gap-3 text-sm md:grid-cols-2">
      <Fact label={t("wealthHome.isin")} value={row.kind === "security" ? row.instrument : t("accountDrawer.notApplicable")} />
      <Fact
        label={t("wealthHome.currentPrice")}
        value={
          detail?.price
            ? `${t("common.chf")} ${formatMoney(locale, detail.price)}${detail.priceDate ? ` · ${formatDate(locale, detail.priceDate.slice(0, 10))}` : ""}`
            : row.price
              ? `${row.priceCurrency ?? t("common.chf")} ${formatMoney(locale, row.price)}`
              : t("common.notAvailable")
        }
      />
      <Fact label={t("wealthHome.quantity")} value={row.quantity} />
      <Fact
        label={t("wealthHome.priceSource")}
        value={detail?.priceSource ? formatPriceSource(locale, detail.priceSource) : t("common.notAvailable")}
      />
      <Fact
        label={t("wealthHome.costPrice")}
        value={costPrice === null ? t("common.notAvailable") : `${t("common.chf")} ${formatMoney(locale, costPrice)}`}
      />
      <Fact
        label={t("wealthHome.pnl")}
        value={row.unrealizedPnl === null ? t("common.notAvailable") : `${t("common.chf")} ${formatMoney(locale, row.unrealizedPnl)}`}
      />
      <Fact
        label={t("wealthHome.costValue")}
        value={row.costBasis === null ? t("common.notAvailable") : `${t("common.chf")} ${formatMoney(locale, row.costBasis)}`}
      />
      <Fact
        label={t("wealthHome.mapping")}
        value={detail?.ticker ? t("wealthHome.mapped", { ticker: detail.ticker }) : t("wealthHome.unmapped")}
      />
    </dl>
  );
}

function Fact({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-3">
      <dt className="text-muted">{label}</dt>
      <dd className="text-right font-medium">{value}</dd>
    </div>
  );
}

/** The instrument in the detail of a row. A coin has its symbol there, and the id of the holding in the row. */
function detailInstrument(row: OpenHoldingRow): string | null {
  return row.kind === "crypto" ? row.ticker : row.instrument;
}

function groupOf(row: OpenHoldingRow): GroupId {
  if (row.kind === "cash" || row.kind === "crypto") {
    return "cash";
  }
  if (/bond|obligation|anleihe|agg/i.test(row.name)) {
    return "bonds";
  }
  return "equity";
}

function sum(values: Array<string | null>): string | null {
  if (values.some((value) => value === null)) {
    return null;
  }
  return String(values.reduce((total, value) => total + Number(value ?? 0), 0));
}
