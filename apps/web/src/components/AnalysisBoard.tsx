import { useMemo, type ReactNode } from "react";

import { allocationOf, CLASS_LABELS, type Allocation } from "../allocation";
import { useI18n } from "../i18n";
import { formatAmount, formatDate, formatPercent } from "../i18n/format";
import type { AnalysisRange, Dashboard, InvestmentAnalysis, PeriodReturn } from "../types";
import { Chart, dateAxis } from "./Chart";
import { Choices, useFrancs } from "./PlanningParts";

const RANGES = [
  { value: "YTD", label: "depot.rangeYtd" },
  { value: "1Y", label: "depot.range1y" },
  { value: "3Y", label: "analysis.range3y" },
  { value: "MAX", label: "depot.rangeMax" },
] as const satisfies ReadonlyArray<{ value: AnalysisRange; label: string }>;

/** How the depots performed, how they are split, and what they cost. */
export function AnalysisBoard({
  dashboard,
  analysis,
  range,
  pending,
  onRange,
  onEditTargets,
  onEditProfiles,
  onLoadPrices,
}: {
  /** It holds what the chosen person owns. */
  dashboard: Dashboard;
  analysis: InvestmentAnalysis;
  range: AnalysisRange;
  pending: boolean;
  onRange: (range: AnalysisRange) => void;
  /** Missing for a viewer, like the two below. */
  onEditTargets?: () => void;
  onEditProfiles?: () => void;
  onLoadPrices?: () => void;
}) {
  const { t, locale } = useI18n();
  const allocation = useMemo(() => allocationOf(dashboard, analysis), [dashboard, analysis]);
  return (
    <>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p className="text-sm text-muted">
          {analysis.from
            ? t("analysis.period", { from: formatDate(locale, analysis.from), to: formatDate(locale, analysis.asOf) })
            : t("analysis.noTransactions")}
        </p>
        <Choices<AnalysisRange>
          label={t("depot.range")}
          options={RANGES.map((item) => ({ value: item.value, label: t(item.label) }))}
          value={range}
          onChange={onRange}
        />
      </div>
      {analysis.from ? (
        <>
          <div className="grid gap-4 md:grid-cols-3">
            <ReturnCard title={t("analysis.depotReturn")} hint={t("analysis.depotReturnHint")} value={analysis.depotReturn} />
            <ReturnCard
              title={t("analysis.personalReturn")}
              hint={t("analysis.personalReturnHint")}
              value={analysis.personalReturn}
            />
            <ReturnCard title={t("analysis.index")} hint={t("analysis.indexHint")} value={analysis.indexReturn} />
          </div>
          <Card title={t("analysis.compareTitle")}>
            <ComparisonChart analysis={analysis} />
            {analysis.indexReturn === null ? (
              <div className="mt-3 flex flex-wrap items-center gap-3 text-sm text-muted">
                <p role="note">{t("analysis.indexMissing")}</p>
                {onLoadPrices ? <SmallButton label={t("depot.load")} disabled={pending} onClick={onLoadPrices} /> : null}
              </div>
            ) : null}
          </Card>
        </>
      ) : null}
      <AllocationCard allocation={allocation} onEditTargets={onEditTargets} onEditProfiles={onEditProfiles} />
      <div className="grid gap-4 md:grid-cols-2">
        <CurrencyCard allocation={allocation} />
        <CostsCard analysis={analysis} allocation={allocation} />
      </div>
    </>
  );
}

function Card({ title, hint, action, children }: { title: string; hint?: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-6">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="font-serif text-xl tracking-tight">{title}</h2>
          {hint ? <p className="mt-1 text-sm text-muted">{hint}</p> : null}
        </div>
        {action}
      </div>
      {children}
    </section>
  );
}

function SmallButton({ label, disabled, onClick }: { label: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className="min-h-10 rounded-full border border-line px-4 text-xs font-semibold text-ink disabled:opacity-60"
    >
      {label}
    </button>
  );
}

function useSignedPercent(): (value: string) => string {
  const { locale } = useI18n();
  return (value) => {
    const text = formatPercent(locale, value);
    return Number(value) >= 0.05 ? `+${text}` : text;
  };
}

function ReturnCard({ title, hint, value }: { title: string; hint: string; value: PeriodReturn | null }) {
  const { t } = useI18n();
  const percent = useSignedPercent();
  return (
    <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <h2 className="text-sm text-muted">{title}</h2>
      <p className="mt-1 font-serif text-3xl tracking-tight">{value ? percent(value.totalPct) : t("analysis.unknown")}</p>
      {value?.perYearPct ? (
        <p className="text-sm font-semibold">{t("analysis.perYear", { percent: percent(value.perYearPct) })}</p>
      ) : null}
      <p className="mt-1 text-xs text-muted">{hint}</p>
    </section>
  );
}

function ComparisonChart({ analysis }: { analysis: InvestmentAnalysis }) {
  const { t, locale } = useI18n();
  const percent = useSignedPercent();
  const { points } = analysis;
  const drawing = useMemo(() => {
    const index = points.map((point) => (point.indexPct === null ? null : Number(point.indexPct)));
    return {
      values: points.map((point) => Number(point.depotPct)),
      lines: [{ key: "index", values: index, color: "var(--color-gold)" }],
      ...dateAxis(locale, points.map((point) => point.date)),
    };
  }, [points, locale]);
  return (
    <Chart
      label={t("analysis.compareTitle")}
      {...drawing}
      unit=" %"
      reading={(index) => ({
        title: formatDate(locale, points[index].date),
        rows: [
          { label: t("analysis.depots"), value: percent(points[index].depotPct) },
          {
            label: t("analysis.index"),
            value: points[index].indexPct === null ? t("analysis.unknown") : percent(points[index].indexPct),
          },
        ],
      })}
      legend={[
        { label: t("analysis.depots"), color: "var(--color-pine)", kind: "line" },
        { label: t("analysis.index"), color: "var(--color-gold)", kind: "line" },
      ]}
    />
  );
}

function AllocationCard({
  allocation,
  onEditTargets,
  onEditProfiles,
}: {
  allocation: Allocation;
  onEditTargets?: () => void;
  onEditProfiles?: () => void;
}) {
  const { t, locale } = useI18n();
  const { currency, rows, total, securities, unpriced } = allocation;
  const percent = (share: number) => formatPercent(locale, String(share * 100));
  const whole = (value: number) => formatAmount(locale, String(Math.round(value)), 0);
  const withTarget = rows.some((row) => row.target !== null);
  const guessed = securities.filter((security) => security.profile.guessed).length;
  return (
    <Card
      title={t("analysis.allocationTitle")}
      hint={t(withTarget ? "analysis.allocationHint" : "analysis.allocationNoTarget")}
      action={
        <div className="flex flex-wrap gap-2">
          {onEditProfiles && securities.length > 0 ? (
            <SmallButton label={t("analysis.editProfiles")} onClick={onEditProfiles} />
          ) : null}
          {onEditTargets ? <SmallButton label={t("analysis.editTargets")} onClick={onEditTargets} /> : null}
        </div>
      }
    >
      {rows.length === 0 ? (
        <p className="mt-4 text-sm text-muted">{t("analysis.nothingHeld")}</p>
      ) : (
        <ul className="mt-3 divide-y divide-line/70">
          {rows.map((row) => (
            <li key={row.assetClass} className="py-3 text-sm">
              <div className="flex items-baseline justify-between gap-3">
                <span className="font-semibold">{t(CLASS_LABELS[row.assetClass])}</span>
                <span className="whitespace-nowrap">
                  {currency} {whole(row.value)}
                </span>
              </div>
              <div className="relative mt-2">
                <div className="h-2.5 overflow-hidden rounded-full bg-sand">
                  <span className="block h-full rounded-full bg-pine-fill" style={{ width: `${row.share * 100}%` }} />
                </div>
                {row.target !== null ? (
                  <span
                    aria-hidden="true"
                    className="absolute -top-1 h-4.5 w-0.5 -translate-x-1/2 bg-ink"
                    style={{ left: `${row.target * 100}%` }}
                  />
                ) : null}
              </div>
              <div className="mt-1.5 flex justify-between gap-3 text-muted">
                <span>
                  {row.target === null
                    ? percent(row.share)
                    : t("analysis.shareAndTarget", { share: percent(row.share), target: percent(row.target) })}
                </span>
                {row.toTarget !== null && Math.abs(row.toTarget) >= 0.5 ? (
                  <span className="whitespace-nowrap">
                    {t(row.toTarget > 0 ? "analysis.belowTarget" : "analysis.aboveTarget", {
                      amount: `${currency} ${whole(Math.abs(row.toTarget))}`,
                    })}
                  </span>
                ) : null}
              </div>
            </li>
          ))}
          <li className="flex justify-between gap-3 py-3 text-sm font-semibold">
            <span>{t("analysis.total")}</span>
            <span>
              {currency} {whole(total)}
            </span>
          </li>
        </ul>
      )}
      {guessed > 0 ? <p className="mt-2 text-xs text-muted">{t("analysis.guessed", { count: String(guessed) })}</p> : null}
      {unpriced > 0 ? <p className="mt-2 text-xs text-gold">{t("analysis.unpriced", { count: String(unpriced) })}</p> : null}
    </Card>
  );
}

const CURRENCY_COLORS = ["var(--color-pine-fill)", "var(--color-gold)", "var(--color-geb)", "var(--color-prop)"];
const colorAt = (index: number) => CURRENCY_COLORS[index] ?? "var(--color-muted)";

function CurrencyCard({ allocation }: { allocation: Allocation }) {
  const { t, locale } = useI18n();
  return (
    <Card title={t("analysis.currencyTitle")} hint={t("analysis.currencyHint")}>
      <div className="mt-4 flex h-3 overflow-hidden rounded-full bg-sand">
        {allocation.currencies.map((item, index) => (
          <span key={item.currency} className="h-full" style={{ width: `${item.share * 100}%`, background: colorAt(index) }} />
        ))}
      </div>
      <dl className="mt-3 divide-y divide-line/70 text-sm">
        {allocation.currencies.map((item, index) => (
          <div key={item.currency} className="flex items-center justify-between gap-3 py-2">
            <dt className="flex items-center gap-2">
              <span className="h-2.5 w-2.5 rounded-full" style={{ background: colorAt(index) }} />
              {item.currency}
            </dt>
            <dd className="font-medium">{formatPercent(locale, String(item.share * 100))}</dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}

function CostsCard({ analysis, allocation }: { analysis: InvestmentAnalysis; allocation: Allocation }) {
  const { t, locale } = useI18n();
  const francs = useFrancs();
  const { costs, currency, securities } = allocation;
  const known = securities.length > costs.unknown;
  const rows = [
    { label: t("analysis.dividends"), hint: t("analysis.inPeriod"), value: francs(Number(analysis.dividendsChf)) },
    {
      label: t("analysis.fundCosts"),
      hint: [
        known ? t("analysis.averageCosts", { percent: formatAmount(locale, costs.averagePct.toFixed(2)) }) : null,
        costs.unknown > 0 ? t("analysis.costsUnknown", { count: String(costs.unknown) }) : null,
      ]
        .filter(Boolean)
        .join(" · "),
      value: known
        ? `${currency} ${formatAmount(locale, String(Math.round(costs.perYear)), 0)}`
        : t("analysis.unknown"),
    },
    {
      label: t("analysis.tradingFees"),
      hint: t(analysis.trades === 1 ? "analysis.tradesOne" : "analysis.trades", { count: String(analysis.trades) }),
      value: francs(Number(analysis.tradingFeesChf)),
    },
  ];
  return (
    <Card title={t("analysis.costsTitle")}>
      <dl className="mt-3 divide-y divide-line/70 text-sm">
        {rows.map((row) => (
          <div key={row.label} className="flex items-center justify-between gap-3 py-3">
            <dt>
              {row.label}
              <span className="block text-xs text-muted">{row.hint}</span>
            </dt>
            <dd className="whitespace-nowrap font-semibold">{row.value}</dd>
          </div>
        ))}
      </dl>
    </Card>
  );
}
