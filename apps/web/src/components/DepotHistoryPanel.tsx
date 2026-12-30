import { useEffect, useMemo, useRef, useState } from "react";

import {
  chartScale,
  depotFiltersMatch,
  depotPillLabel,
  formatDepotAxisDate,
  normalizeDepotRange,
  rangePerformance,
} from "../depotChart";
import { useI18n } from "../i18n";
import { formatAmount, formatDate, formatMoney, formatPercent, formatSigned } from "../i18n/format";
import type { DepotHistory, DepotHistoryPoint, DepotHistoryQuery } from "../types";
import { scrubHandlers } from "./chartScrub";

const RANGES = [
  { key: "1M", label: "depot.range1m" },
  { key: "3M", label: "depot.range3m" },
  { key: "6M", label: "depot.range6m" },
  { key: "YTD", label: "depot.rangeYtd" },
  { key: "1Y", label: "depot.range1y" },
  { key: "MAX", label: "depot.rangeMax" },
] as const;

const PILLARS = [
  { key: "all", label: "depot.allDepots" },
  { key: "free_assets", label: "depot.pillarFree" },
  { key: "pillar3a", label: "depot.pillar3a" },
  { key: "pillar2", label: "depot.pillar2" },
] as const;

export function DepotHistoryPanel({
  depot,
  filters,
  baseCurrency,
  loading = false,
  refreshing = false,
  lockedAccountKey = null,
  compact = false,
  onFilters,
  onRefresh,
}: {
  depot: DepotHistory | null;
  filters: DepotHistoryQuery;
  baseCurrency: string;
  loading?: boolean;
  refreshing?: boolean;
  lockedAccountKey?: string | null;
  compact?: boolean;
  onFilters?: (filters: DepotHistoryQuery) => void;
  onRefresh?: () => void;
}) {
  const { t, locale } = useI18n();
  const [hover, setHover] = useState<number | null>(null);
  const onRefreshRef = useRef(onRefresh);
  const autoRefresh = useRef(false);
  onRefreshRef.current = onRefresh;

  const range = normalizeDepotRange(filters.range);
  const category = filters.category && filters.category.length > 0 ? filters.category : "all";
  const accountKey = lockedAccountKey ?? filters.accountKey ?? null;
  const matched = depotFiltersMatch(depot, { ...filters, range, category, accountKey });
  const visible = matched ? depot : null;

  useEffect(() => {
    setHover(null);
  }, [range, category, accountKey, visible?.asOf, visible?.points.length]);

  useEffect(() => {
    if (autoRefresh.current || !visible || visible.coverage.historicalFetched || visible.points.length === 0) {
      return;
    }
    if (!onRefreshRef.current) {
      return;
    }
    autoRefresh.current = true;
    onRefreshRef.current();
  }, [visible]);

  const points = visible?.points ?? [];
  const active = hover !== null ? points[hover] ?? null : points.at(-1) ?? null;
  const names = visible?.coverage.fallbackPositions.map((position) => position.name || position.isin).join(", ") ?? "";
  const period = rangePerformance(points, range);
  const performanceHint =
    range === "MAX" ? t("depot.performanceHintMax") : t("depot.performanceHintPeriod");
  const accounts = depot?.accounts ?? [];

  function emit(next: Partial<DepotHistoryQuery>) {
    onFilters?.({
      range,
      category,
      accountKey,
      ownerId: filters.ownerId,
      ...next,
    });
  }

  return (
    <section
      className={`rounded-[18px] border border-line bg-card ${compact ? "p-3 sm:p-4" : "p-4 sm:p-5"}`}
      data-depot-range={visible ? normalizeDepotRange(visible.range) : range}
      data-depot-category={visible?.category ?? category}
      data-depot-account={visible?.accountKey ?? accountKey ?? ""}
      data-depot-owner={visible?.ownerId ?? filters.ownerId ?? ""}
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className={`font-serif tracking-tight ${compact ? "text-xl" : "text-2xl"}`}>
            {compact ? t("accountDrawer.depotHistory") : t("depot.title")}
          </h2>
          {compact ? null : <p className="mt-1 text-sm text-muted">{t("depot.subtitle")}</p>}
        </div>
        {onRefresh ? (
          <button
            type="button"
            disabled={refreshing}
            onClick={() => onRefresh()}
            className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand disabled:opacity-60"
          >
            {refreshing ? t("depot.loading") : t("depot.load")}
          </button>
        ) : null}
      </div>
      <div className="mt-4 flex flex-col gap-3">
        {lockedAccountKey ? null : (
          <div>
            <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("depot.scope")}</p>
            <div role="group" aria-label={t("depot.scope")} className="mt-2 flex flex-wrap gap-2">
              {PILLARS.map((item) => (
                <FilterPill
                  key={item.key}
                  pressed={accountKey === null && category === item.key}
                  label={t(item.label)}
                  onClick={() => emit({ accountKey: null, category: item.key })}
                />
              ))}
              {accounts.map((account) => (
                <FilterPill
                  key={account.key}
                  pressed={accountKey === account.key}
                  label={depotPillLabel(account, accounts, (value) => pillarName(t, value))}
                  onClick={() => emit({ accountKey: account.key, category: "all" })}
                />
              ))}
            </div>
          </div>
        )}
        <div>
          <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("depot.range")}</p>
          <div role="group" aria-label={t("depot.range")} className="mt-2 flex w-fit max-w-full flex-wrap rounded-full bg-sand p-1">
            {RANGES.map((item) => (
              <button
                key={item.key}
                type="button"
                aria-pressed={range === item.key}
                onClick={() => emit({ range: item.key })}
                className={`min-h-11 rounded-full px-3 py-1 text-xs font-semibold ${
                  range === item.key ? "bg-card text-ink shadow-sm" : "text-muted"
                }`}
              >
                {t(item.label)}
              </button>
            ))}
          </div>
        </div>
      </div>
      {loading && !visible ? <p className="mt-6 text-sm text-muted">{t("common.loading")}</p> : null}
      {visible && points.length === 0 ? <p className="mt-6 text-sm text-muted">{t("depot.empty")}</p> : null}
      {visible && points.length > 0 && active ? (
        <>
          <div className="mt-4 grid gap-3 sm:grid-cols-3">
            <Kpi label={t("depot.value")} value={visible.summary.marketValueChf} suffix={baseCurrency} />
            <Kpi label={t("depot.invested")} value={visible.summary.investedCapitalChf} suffix={baseCurrency} />
            <PerformanceKpi
              label={t("depot.performance")}
              amount={period?.amount ?? "0"}
              percent={period?.percent ?? "0"}
              suffix={baseCurrency}
              hint={performanceHint}
              realizedGainChf={visible.summary.realizedGainChf}
              dividendsChf={visible.summary.dividendsChf}
            />
          </div>
          <div className="relative mt-4">
            <DepotChart
              points={points}
              range={range}
              hover={hover}
              onHover={setHover}
              label={t("depot.title")}
              compact={compact}
            />
            <div className="mt-2 rounded-xl border border-line bg-card/95 px-3 py-2 text-sm" data-depot-active-date={active.date}>
              <p className="font-semibold">{formatDate(locale, active.date)}</p>
              <p className="mt-1">
                {t("depot.market")}: {formatMoney(locale, active.marketValueChf)} {baseCurrency}
              </p>
              <p>
                {t("depot.investedLine")}: {formatMoney(locale, active.investedCapitalChf)} {baseCurrency}
              </p>
              <p>
                {t("depot.diff")}: {formatSigned(locale, active.unrealizedPnlChf)} {baseCurrency} ({formatPercent(locale, active.returnPct)})
              </p>
            </div>
          </div>
          <div className="mt-3 flex flex-wrap items-center gap-3 text-xs text-muted">
            <span className="inline-flex items-center gap-1.5">
              <span className="h-0.5 w-4 bg-pine" />
              {t("depot.market")}
            </span>
            <span className="inline-flex items-center gap-1.5">
              <span className="h-0 w-4 border-t border-dashed border-ink" />
              {t("depot.investedLine")}
            </span>
          </div>
          {visible.coverage.fallbackCount > 0 ? (
            <p role="note" className="mt-3 text-sm text-muted">
              {t("depot.fallback", { names })}
            </p>
          ) : null}
        </>
      ) : null}
    </section>
  );
}

function pillarName(
  t: (key: "depot.pillarFree" | "depot.pillar3a" | "depot.pillar2" | "depot.allDepots") => string,
  category: string,
): string {
  if (category === "pillar3a") {
    return t("depot.pillar3a");
  }
  if (category === "pillar2") {
    return t("depot.pillar2");
  }
  if (category === "free_assets") {
    return t("depot.pillarFree");
  }
  return t("depot.allDepots");
}

function FilterPill({ pressed, label, onClick }: { pressed: boolean; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={`min-h-11 rounded-full px-3 py-1 text-xs font-semibold ${
        pressed ? "bg-pine-fill text-white" : "bg-sand text-muted"
      }`}
    >
      {label}
    </button>
  );
}

function Kpi({ label, value, suffix }: { label: string; value: string; suffix: string }) {
  const { locale } = useI18n();
  return (
    <div>
      <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{label}</p>
      <p className="mt-2 font-serif text-2xl tracking-tight">
        {formatMoney(locale, value)} {suffix}
      </p>
    </div>
  );
}

function PerformanceKpi({
  label,
  amount,
  percent,
  suffix,
  hint,
  realizedGainChf,
  dividendsChf,
}: {
  label: string;
  amount: string;
  percent: string;
  suffix: string;
  hint: string;
  realizedGainChf?: string;
  dividendsChf?: string;
}) {
  const { t, locale } = useI18n();
  const negative = amount.startsWith("-");
  const realized = realizedGainChf ?? "0";
  const dividends = dividendsChf ?? "0";
  const showBreakdown = !isZeroAmount(realized) || !isZeroAmount(dividends);
  return (
    <div>
      <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{label}</p>
      <p className={`mt-2 font-serif text-2xl tracking-tight ${negative ? "text-clay" : "text-pine"}`}>
        {formatSigned(locale, amount)} {suffix}
        <span className={`ml-2 rounded-full px-2 py-0.5 text-xs font-semibold ${negative ? "bg-clay-soft text-clay" : "bg-pine-soft text-pine"}`}>
          {formatPercent(locale, percent)}
        </span>
      </p>
      <p className="mt-1 text-xs text-muted">{hint}</p>
      {showBreakdown ? (
        <p className="mt-1 text-xs text-muted">
          {t("depot.realizedDividends", {
            realized: `${formatSigned(locale, realized)} ${suffix}`,
            dividends: `${formatSigned(locale, dividends)} ${suffix}`,
          })}
        </p>
      ) : null}
    </div>
  );
}

function isZeroAmount(value: string): boolean {
  const numeric = Number(value);
  return !Number.isFinite(numeric) || numeric === 0;
}

function DepotChart({
  points,
  range,
  hover,
  onHover,
  label,
  compact,
}: {
  points: DepotHistoryPoint[];
  range: string;
  hover: number | null;
  onHover: (index: number | null) => void;
  label: string;
  compact: boolean;
}) {
  const { locale } = useI18n();
  const width = 760;
  const height = compact ? 220 : 280;
  const padX = 72;
  const padY = 24;
  const scale = useMemo(() => chartScale(points), [points]);
  const xAt = (index: number) => padX + (index / Math.max(points.length - 1, 1)) * (width - padX * 2);
  const yAt = (value: number) => padY + (1 - (value - scale.min) / scale.span) * (height - padY * 2);
  const market = points.map((point) => Number(point.marketValueChf));
  const invested = points.map((point) => Number(point.investedCapitalChf));
  const marketLine = linePath(market, xAt, yAt);
  const area = `${marketLine} L${xAt(market.length - 1)} ${yAt(scale.min)} L${xAt(0)} ${yAt(scale.min)} Z`;
  const hoverPoint = hover !== null ? { x: xAt(hover), y: yAt(market[hover] ?? 0) } : null;
  const ticks = [0, 0.5, 1];
  const dateIndexes = dateLabelIndexes(points.length);

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      className={`block w-full ${compact ? "h-44 sm:h-56" : "h-52 sm:h-72"}`}
      role="img"
      aria-label={label}
      data-chart-min={String(scale.min)}
      {...scrubHandlers(points.length, { viewWidth: width, viewHeight: height, padX }, onHover)}
    >
      <defs>
        <linearGradient id="depot-market-fill" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="var(--color-pine)" stopOpacity="0.28" />
          <stop offset="100%" stopColor="var(--color-pine)" stopOpacity="0.02" />
        </linearGradient>
      </defs>
      {ticks.map((tick) => {
        const value = scale.min + (1 - tick) * scale.span;
        const y = padY + tick * (height - padY * 2);
        return (
          <g key={tick}>
            <line x1={padX} x2={width - padX} y1={y} y2={y} stroke="var(--color-line)" strokeWidth="1" />
            <text x={8} y={y + 4} fill="var(--color-muted)" fontSize="14">
              {formatAmount(locale, String(Math.round(value)), 0)}
            </text>
          </g>
        );
      })}
      <path d={area} fill="url(#depot-market-fill)" />
      <path d={linePath(invested, xAt, yAt)} fill="none" stroke="var(--color-ink)" strokeWidth="2" strokeDasharray="7 5" strokeLinejoin="round" />
      <path d={marketLine} fill="none" stroke="var(--color-pine)" strokeWidth="2.6" strokeLinejoin="round" strokeLinecap="round" />
      {dateIndexes.map((index) => (
        <text key={points[index].date} x={xAt(index)} y={height - 4} fill="var(--color-muted)" fontSize="13" textAnchor="middle">
          {formatDepotAxisDate(points[index].date, range, points)}
        </text>
      ))}
      {hoverPoint ? <circle cx={hoverPoint.x} cy={hoverPoint.y} r="5" fill="var(--color-pine)" stroke="var(--color-card)" strokeWidth="2" /> : null}
    </svg>
  );
}

function linePath(values: number[], xAt: (index: number) => number, yAt: (value: number) => number): string {
  return values.map((value, index) => `${index === 0 ? "M" : "L"}${xAt(index).toFixed(1)} ${yAt(value).toFixed(1)}`).join(" ");
}

function dateLabelIndexes(length: number): number[] {
  if (length <= 1) {
    return [0];
  }
  if (length === 2) {
    return [0, 1];
  }
  return [0, Math.floor((length - 1) / 2), length - 1];
}
