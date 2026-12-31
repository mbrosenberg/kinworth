import { useMemo, useState } from "react";

import { subtractDecimal } from "../decimal";
import {
  filterHistoryRange,
  hasOtherLayer,
  monthlyCheckins,
  pillarBreakdown,
  pillarLayers,
  rangeDelta,
  withoutPillar2,
  withoutPillar2And3a,
  type HistoryMode,
  type HistoryRange,
} from "../historyChart";
import { useI18n, type Locale } from "../i18n";
import { formatDate, formatMoney, formatPercent, formatSigned } from "../i18n/format";
import { shareOf, type WealthTotals } from "../pillars";
import { dateInTimezone, timezoneAbbreviation } from "../timezone";
import type { DepotHistory, DepotHistoryQuery, HistoryStatus, NetWorthSnapshot, WealthHistory, WealthPoint } from "../types";
import { Chart, dateAxis, type ChartBand, type ChartLegendItem, type ChartLine } from "./Chart";
import { DepotHistoryPanel } from "./DepotHistoryPanel";
import { Money } from "./Money";
import { OverlaySheet } from "./OverlaySheet";
import { WealthGapsNote } from "./WealthGapsNote";

const RANGES: { key: HistoryRange; label: "history.range1m" | "history.range3m" | "history.range6m" | "history.rangeYtd" | "history.range1y" | "history.rangeAll" }[] = [
  { key: "1m", label: "history.range1m" },
  { key: "3m", label: "history.range3m" },
  { key: "6m", label: "history.range6m" },
  { key: "ytd", label: "history.rangeYtd" },
  { key: "1y", label: "history.range1y" },
  { key: "all", label: "history.rangeAll" },
];

const FREE_COLOR = "var(--color-pine)";
const PILLAR3A_COLOR = "var(--color-geb)";
const PILLAR2_COLOR = "var(--color-anl)";
/** Net property and other assets above the three pillars. */
const OTHER_COLOR = "var(--color-prop)";
/** Net debt, drawn over the top of the pillar stack down to the total. */
const DEBT_COLOR = "var(--color-clay)";

export function HistoryView({
  points,
  wealth,
  totals,
  status,
  baseCurrency,
  pendingMark,
  pendingImport,
  initialRange = "all",
  initialMode = "pillars",
  initialSeries = "wealth",
  depot = null,
  depotFilters = { range: "1Y", category: "all", accountKey: null },
  depotLoading = false,
  depotRefreshing = false,
  embedded = false,
  onDepotFilters,
  onRefreshDepot,
  onImport,
  onMarkMonthly,
}: {
  /** Stored snapshots, for the log of monthly updates. */
  points: NetWorthSnapshot[];
  /** Net worth per day, for the chart. */
  wealth: WealthHistory;
  totals: WealthTotals | null;
  status: HistoryStatus | null;
  baseCurrency: string;
  pendingMark: boolean;
  pendingImport: boolean;
  initialRange?: HistoryRange;
  initialMode?: HistoryMode;
  initialSeries?: "wealth" | "depots";
  depot?: DepotHistory | null;
  depotFilters?: DepotHistoryQuery;
  depotLoading?: boolean;
  depotRefreshing?: boolean;
  embedded?: boolean;
  onDepotFilters?: (filters: DepotHistoryQuery) => void;
  onRefreshDepot?: () => void;
  /** Left out for someone who may only read, like `onMarkMonthly` and `onRefreshDepot`. */
  onImport?: (csv: string) => void;
  onMarkMonthly?: () => void;
}) {
  const { t, locale } = useI18n();
  const [series, setSeries] = useState<"wealth" | "depots">(initialSeries);
  const [range, setRange] = useState<HistoryRange>(initialRange);
  const [mode, setMode] = useState<HistoryMode>(initialMode);
  const [importOpen, setImportOpen] = useState(false);
  const visible = useMemo(() => filterHistoryRange(wealth.points, range), [wealth, range]);
  const change = rangeDelta(visible);
  const checkins = monthlyCheckins(points).slice().reverse();

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div role="group" aria-label={t("depot.title")} className="flex w-fit max-w-full rounded-full bg-sand p-1">
        <ModeButton pressed={series === "wealth"} label={t("depot.seriesWealth")} onClick={() => setSeries("wealth")} />
        <ModeButton pressed={series === "depots"} label={t("depot.seriesDepots")} onClick={() => setSeries("depots")} />
      </div>
      {series === "depots" ? (
        <DepotHistoryPanel
          depot={depot}
          filters={depotFilters}
          baseCurrency={baseCurrency}
          loading={depotLoading}
          refreshing={depotRefreshing}
          onFilters={onDepotFilters}
          onRefresh={onRefreshDepot}
        />
      ) : null}
      {series === "wealth" ? (
      <>
      {!embedded && totals ? <HistorySummary totals={totals} /> : null}
      <section className="rounded-[18px] border border-line bg-card p-4 sm:p-5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <h2 className="font-serif text-2xl tracking-tight">{t("timeline.title")}</h2>
            <p className="mt-1 text-sm text-muted">{t("timeline.subtitle")}</p>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <div role="group" aria-label={t("timeline.title")} className="flex rounded-full bg-sand p-1">
              {RANGES.map((item) => (
                <button
                  key={item.key}
                  type="button"
                  aria-pressed={range === item.key}
                  onClick={() => setRange(item.key)}
                  className={`min-h-11 rounded-full px-3 py-1 text-xs font-semibold ${
                    range === item.key ? "bg-card text-ink shadow-sm" : "text-muted"
                  }`}
                >
                  {t(item.label)}
                </button>
              ))}
            </div>
            <div role="group" aria-label={t("timeline.modePillars")} className="flex rounded-full bg-sand p-1">
              <ModeButton pressed={mode === "pillars"} label={t("timeline.modePillars")} onClick={() => setMode("pillars")} />
              <ModeButton pressed={mode === "total"} label={t("timeline.modeTotal")} onClick={() => setMode("total")} />
            </div>
          </div>
        </div>
        {visible.length > 0 ? (
          <div className="mt-4 grid gap-3 sm:grid-cols-3">
            <Kpi
              label={t("timeline.current")}
              value={visible.at(-1)?.totalNetWorth ?? null}
              suffix={baseCurrency}
              whole={embedded}
            />
            <div>
              <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("timeline.periodDelta")}</p>
              {change ? (
                <p className={`mt-2 font-serif text-2xl tracking-tight ${change.amount.startsWith("-") ? "text-clay" : "text-pine"}`}>
                  {formatSigned(locale, change.amount)} {baseCurrency}
                  <span className={`ml-2 rounded-full px-2 py-0.5 text-xs font-semibold ${change.amount.startsWith("-") ? "bg-clay-soft text-clay" : "bg-pine-soft text-pine"}`}>
                    {formatPercent(locale, change.percent)}
                  </span>
                </p>
              ) : (
                <p className="mt-2 text-sm text-muted">{t("common.notAvailable")}</p>
              )}
              {change && change.from !== visible[0].snapshotDate ? (
                <p className="mt-1 text-xs text-muted">{t("timeline.deltaFrom", { date: formatDate(locale, change.from) })}</p>
              ) : null}
            </div>
            <div>
              <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("timeline.period", {
                from: formatDate(locale, visible[0].snapshotDate),
                to: formatDate(locale, visible.at(-1)?.snapshotDate ?? visible[0].snapshotDate),
              })}</p>
            </div>
          </div>
        ) : null}
        {visible.length < 2 ? (
          <div className="mt-6 space-y-3">
            <p className="text-sm text-muted">
              {visible.length === 0 ? t("timeline.empty") : t("timeline.single")}{" "}
              {onImport ? t(visible.length === 0 ? "timeline.emptyFix" : "timeline.singleFix") : null}
            </p>
            {visible.length === 1 ? (
              <p className="font-serif text-2xl tracking-tight">
                <Money value={visible[0].totalNetWorth} /> {baseCurrency}
              </p>
            ) : null}
            <p className="text-sm text-pine">
              {status?.autoSnapshotEnabled === false ? t("timeline.autoDisabled") : t("timeline.autoActive")}
            </p>
            {onImport ? (
              <button
                type="button"
                onClick={() => setImportOpen(true)}
                className="rounded-xl bg-pine-fill px-3 py-1.5 text-sm font-semibold text-white"
              >
                {t("timeline.importHistory")}
              </button>
            ) : null}
          </div>
        ) : (
          <WealthChart points={visible} mode={mode} baseCurrency={baseCurrency} />
        )}
        <WealthGapsNote points={visible} gaps={wealth.gaps} canEdit={onMarkMonthly !== undefined} />
        <div className="mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-line/80 pt-4">
          <StatusBadge status={status} />
          <div className="flex flex-wrap gap-2">
            {onImport ? (
              <button
                type="button"
                onClick={() => setImportOpen(true)}
                className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand"
              >
                {t("timeline.importHistory")}
              </button>
            ) : null}
            {onMarkMonthly ? (
              <button
                type="button"
                disabled={pendingMark}
                onClick={onMarkMonthly}
                className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
              >
                {pendingMark ? t("timeline.marking") : t("timeline.markMonthly")}
              </button>
            ) : null}
          </div>
        </div>
      </section>
      <div className="grid gap-4 lg:grid-cols-2">
        <details className="rounded-[18px] border border-line bg-card p-4 sm:p-5">
          <summary className="cursor-pointer font-serif text-xl tracking-tight">
            {t("wealthHome.pastUpdates")}
            <span className="ml-2 text-sm font-sans font-normal text-muted">
              {t("wealthHome.pastCount", { count: String(checkins.length) })}
            </span>
          </summary>
          {checkins.length === 0 ? (
            <p className="mt-3 text-sm text-muted">{t("timeline.logEmpty")}</p>
          ) : (
            <>
              <div className="mt-3 space-y-2 sm:hidden">
                {checkins.map((point, index) => {
                  const previous = checkins[index + 1];
                  const delta = previous ? subtractDecimal(point.totalNetWorth, previous.totalNetWorth) : null;
                  return (
                    <article
                      key={`${point.snapshotDate}-${point.ownerId ?? "all"}`}
                      className="rounded-2xl border border-line px-3 py-3"
                    >
                      <div className="flex items-start justify-between gap-3">
                        <p className="font-medium">{formatDate(locale, point.snapshotDate)}</p>
                        <span className="rounded-full bg-sand px-2 py-0.5 text-xs font-semibold text-ink">
                          {sourceLabel(t, point.source)}
                        </span>
                      </div>
                      <p className="mt-2 text-sm">
                        <Money value={point.totalNetWorth} /> {baseCurrency}
                      </p>
                      <p className={`mt-1 text-sm ${delta?.startsWith("-") ? "text-clay" : "text-pine"}`}>
                        {delta ? `${formatSigned(locale, delta)} ${baseCurrency}` : t("common.notAvailable")}
                      </p>
                    </article>
                  );
                })}
              </div>
              <div className="mt-3 hidden overflow-x-auto sm:block">
                <table className="w-full text-left text-sm">
                  <thead className="text-xs uppercase tracking-[0.12em] text-muted">
                    <tr>
                      <th className="py-2 font-semibold">{t("timeline.logDate")}</th>
                      <th className="py-2 font-semibold">{t("timeline.logTotal")}</th>
                      <th className="py-2 font-semibold">{t("timeline.logDelta")}</th>
                      <th className="py-2 font-semibold">{t("timeline.logSource")}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {checkins.map((point, index) => {
                      const previous = checkins[index + 1];
                      const delta = previous ? subtractDecimal(point.totalNetWorth, previous.totalNetWorth) : null;
                      return (
                        <tr key={`${point.snapshotDate}-${point.ownerId ?? "all"}`} className="border-t border-line/70">
                          <td className="py-2">{formatDate(locale, point.snapshotDate)}</td>
                          <td className="py-2">
                            <Money value={point.totalNetWorth} /> {baseCurrency}
                          </td>
                          <td className={`py-2 ${delta?.startsWith("-") ? "text-clay" : "text-pine"}`}>
                            {delta ? `${formatSigned(locale, delta)} ${baseCurrency}` : t("common.notAvailable")}
                          </td>
                          <td className="py-2">
                            <span className="rounded-full bg-sand px-2 py-0.5 text-xs font-semibold text-ink">
                              {sourceLabel(t, point.source)}
                            </span>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </details>
        <section className="rounded-[18px] border border-line bg-card p-4 sm:p-5">
          <h3 className="font-serif text-xl tracking-tight">{t("timeline.howTitle")}</h3>
          <ul className="mt-3 space-y-3 text-sm text-muted">
            <li>{t("timeline.howDaily", { time: status?.scheduleTime ?? "22:30", tz: timezoneAbbreviation(locale, status?.scheduleTimezone) })}</li>
            {onMarkMonthly ? <li>{t("timeline.howMonthly")}</li> : null}
            {onImport ? <li>{t("timeline.howImport")}</li> : null}
          </ul>
        </section>
      </div>
      {importOpen && onImport ? (
        <ImportHistoryModal
          pending={pendingImport}
          onClose={() => setImportOpen(false)}
          onImport={(csv) => {
            onImport(csv);
            setImportOpen(false);
          }}
        />
      ) : null}
      </>
      ) : null}
    </div>
  );
}

function HistorySummary({ totals }: { totals: WealthTotals }) {
  const { t, locale } = useI18n();
  return (
    <section className="rounded-[18px] border border-line bg-card p-4 sm:p-5">
      {totals.liabilityUnvalued ? (
        <p role="status" className="mb-4 rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
          {t("summary.liabilityUnvalued")}
        </p>
      ) : null}
      <div className="grid gap-4 lg:grid-cols-[minmax(0,1.3fr)_minmax(16rem,0.9fr)]">
        <div className="grid gap-4 sm:grid-cols-3">
          <SummaryMetric label={t("summary.totalWealth")} value={totals.totalWealth} large />
          <SummaryMetric label={`– ${t("summary.withoutPillar2")}`} value={totals.withoutPillar2} />
          <SummaryMetric label={`– ${t("summary.withoutPillar23a")}`} value={totals.withoutPillar2And3a} />
        </div>
        <div className="grid gap-2 sm:grid-cols-3 lg:grid-cols-1">
          <PillarChip color={FREE_COLOR} label={t("pillars.freeTitle")} value={totals.freeAssets} share={shareOf(totals.freeAssets, totals.totalWealth)} locale={locale} />
          <PillarChip color={PILLAR3A_COLOR} label={t("pillars.pillar3aTitle")} value={totals.pillar3a} share={shareOf(totals.pillar3a, totals.totalWealth)} locale={locale} />
          <PillarChip color={PILLAR2_COLOR} label={t("pillars.pillar2Title")} value={totals.pillar2} share={shareOf(totals.pillar2, totals.totalWealth)} locale={locale} />
          {totals.realEstateNet !== "0" ? (
            <PillarChip color={OTHER_COLOR} label={t("timeline.tooltipOther")} value={totals.realEstateNet} share={shareOf(totals.realEstateNet, totals.totalWealth)} locale={locale} />
          ) : null}
        </div>
      </div>
    </section>
  );
}

function SummaryMetric({ label, value, large = false }: { label: string; value: string | null; large?: boolean }) {
  const { t } = useI18n();
  return (
    <article>
      <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{label}</p>
      <p className={`mt-2 font-serif tracking-tight ${large ? "text-3xl" : "text-2xl"}`}>
        <Money value={value} />
      </p>
      <p className="mt-1 text-sm text-muted">{t("header.chfBadge")}</p>
    </article>
  );
}

function PillarChip({
  color,
  label,
  value,
  share,
  locale,
}: {
  color: string;
  label: string;
  value: string | null;
  share: string | null;
  locale: Locale;
}) {
  const { t } = useI18n();
  return (
    <div className="flex items-center justify-between gap-3 rounded-2xl bg-sand/50 px-3 py-2">
      <span className="inline-flex items-center gap-2 text-sm font-medium">
        <span className="h-2.5 w-2.5 rounded-full" style={{ background: color }} />
        {label}
      </span>
      <span className="text-right text-sm">
        <Money value={value} />
        <span className="ml-2 text-xs text-muted">{share === null ? t("common.notAvailable") : formatPercent(locale, share)}</span>
      </span>
    </div>
  );
}

function ModeButton({ pressed, label, onClick }: { pressed: boolean; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={`min-h-11 rounded-full px-3 py-1 text-xs font-semibold ${pressed ? "bg-card text-ink shadow-sm" : "text-muted"}`}
    >
      {label}
    </button>
  );
}

function Kpi({
  label,
  value,
  suffix,
  whole = false,
}: {
  label: string;
  value: string | null;
  suffix: string;
  whole?: boolean;
}) {
  return (
    <div>
      <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{label}</p>
      <p className="mt-2 font-serif text-2xl tracking-tight">
        <Money value={value} whole={whole} /> {suffix}
      </p>
    </div>
  );
}

function StatusBadge({ status }: { status: HistoryStatus | null }) {
  const { t, locale } = useI18n();
  if (!status) {
    return null;
  }
  // The server dates snapshots in the schedule time zone, so "today" is that zone's date.
  const last = status.lastSnapshotDate
    ? status.lastSnapshotDate === dateInTimezone(status.scheduleTimezone)
      ? t("timeline.lastToday")
      : t("timeline.lastOn", { date: formatDate(locale, status.lastSnapshotDate) })
    : t("timeline.lastNone");
  const schedule = status.autoSnapshotEnabled
    ? t("timeline.statusActive", { time: status.scheduleTime, tz: timezoneAbbreviation(locale, status.scheduleTimezone) })
    : t("timeline.statusDisabled");
  return (
    <p className="inline-flex items-center gap-2 rounded-full bg-pine-soft px-3 py-1 text-xs font-semibold text-pine">
      <span className="h-2 w-2 rounded-full bg-pine" />
      {schedule} · {last}
    </p>
  );
}

function MonthlyBadge() {
  const { t } = useI18n();
  return (
    <span className="rounded-full bg-gold-soft px-2 py-0.5 text-xs font-semibold text-gold">{t("timeline.monthlyUpdate")}</span>
  );
}

function WealthChart({ points, mode, baseCurrency }: { points: WealthPoint[]; mode: HistoryMode; baseCurrency: string }) {
  const { t, locale } = useI18n();
  const totals = points.map((point) => Number(point.totalNetWorth));
  const marks = points.flatMap((point, index) => (point.isMonthlyCheckin ? [index] : []));
  const legend: ChartLegendItem[] = [{ label: t("summary.totalWealth"), color: "var(--color-pine)", kind: "line" }];
  const showOther = mode === "pillars" && hasOtherLayer(points);
  const bands: ChartBand[] = [];
  const lines: ChartLine[] = [];
  if (mode === "pillars") {
    const layers = pillarLayers(points);
    bands.push(
      { key: "free", ...layers.free, color: FREE_COLOR },
      { key: "pillar3a", ...layers.pillar3a, color: PILLAR3A_COLOR },
      { key: "pillar2", ...layers.pillar2, color: PILLAR2_COLOR },
    );
    legend.push(
      { label: t("timeline.tooltipFree"), color: FREE_COLOR, kind: "area" },
      { label: t("timeline.tooltip3a"), color: PILLAR3A_COLOR, kind: "area" },
      { label: t("timeline.tooltip2"), color: PILLAR2_COLOR, kind: "area" },
    );
    if (showOther) {
      const tops = layers.pillar2.upper;
      bands.push(
        { key: "other", lower: tops, upper: tops.map((top, index) => Math.max(top, totals[index])), color: OTHER_COLOR },
        { key: "debt", lower: tops.map((top, index) => Math.min(top, totals[index])), upper: tops, color: DEBT_COLOR },
      );
      legend.push({ label: t("timeline.tooltipOther"), color: OTHER_COLOR, kind: "area" });
    }
  } else {
    lines.push(
      { key: "without2", values: points.map((point) => Number(withoutPillar2(point))), color: PILLAR3A_COLOR },
      { key: "without23a", values: points.map((point) => Number(withoutPillar2And3a(point))), color: PILLAR2_COLOR },
    );
    legend.push(
      { label: t("summary.withoutPillar2"), color: PILLAR3A_COLOR, kind: "line" },
      { label: t("summary.withoutPillar23a"), color: PILLAR2_COLOR, kind: "line" },
    );
  }
  if (marks.length > 0) {
    legend.push({ label: t("timeline.legendMonthly"), color: "var(--color-pine)", kind: "mark" });
  }
  const amount = (value: string) => `${formatMoney(locale, value)} ${baseCurrency}`;

  return (
    <Chart
      label={t("timeline.title")}
      values={totals}
      lines={lines}
      bands={bands}
      marks={marks}
      {...dateAxis(locale, points.map((point) => point.snapshotDate))}
      legend={legend}
      reading={(index) => {
        const point = points[index];
        const parts = pillarBreakdown(point);
        const rows = [
          {
            label: t(point.complete === false ? "timeline.tooltipKnown" : "timeline.tooltipTotal"),
            value: amount(point.totalNetWorth),
          },
        ];
        if (mode === "pillars") {
          rows.push(
            { label: t("timeline.tooltipFree"), value: amount(parts.free) },
            { label: t("timeline.tooltip3a"), value: amount(parts.pillar3a) },
            { label: t("timeline.tooltip2"), value: amount(parts.pillar2) },
          );
          if (showOther) {
            rows.push({ label: t("timeline.tooltipOther"), value: `${formatSigned(locale, parts.other)} ${baseCurrency}` });
          }
        } else {
          rows.push(
            { label: t("summary.withoutPillar2"), value: amount(withoutPillar2(point)) },
            { label: t("summary.withoutPillar23a"), value: amount(withoutPillar2And3a(point)) },
          );
        }
        return {
          title: formatDate(locale, point.snapshotDate),
          badge: point.isMonthlyCheckin ? <MonthlyBadge /> : null,
          rows,
        };
      }}
    />
  );
}

function ImportHistoryModal({
  pending,
  onClose,
  onImport,
}: {
  pending: boolean;
  onClose: () => void;
  onImport: (csv: string) => void;
}) {
  const { t } = useI18n();
  const [csv, setCsv] = useState("");
  return (
    <OverlaySheet
      onClose={onClose}
      closeLabel={t("timeline.close")}
      ariaLabel={t("timeline.importTitle")}
      maxWidthClass="sm:max-w-lg"
    >
      <h3 className="font-serif text-xl tracking-tight">{t("timeline.importTitle")}</h3>
      <p className="mt-2 text-sm text-muted">{t("timeline.importHint")}</p>
      <p className="mt-2 font-mono text-xs text-muted">{t("timeline.example")}</p>
      <label className="mt-4 block text-sm font-semibold">
        {t("timeline.importFile")}
        <input
          type="file"
          accept=".csv,text/csv"
          className="mt-2 block min-h-11 w-full text-base sm:text-sm"
          onChange={(event) => {
            const file = event.target.files?.[0];
            if (!file) {
              return;
            }
            void file.text().then(setCsv);
          }}
        />
      </label>
      <label className="mt-4 block text-sm font-semibold">
        {t("timeline.importPaste")}
        <textarea
          value={csv}
          onChange={(event) => setCsv(event.target.value)}
          className="mt-2 min-h-32 w-full rounded-xl border border-line bg-sand/40 p-3 font-mono text-base sm:text-xs"
        />
      </label>
      <div className="mt-4 flex justify-end gap-2">
        <button type="button" onClick={onClose} className="min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold">
          {t("timeline.close")}
        </button>
        <button
          type="button"
          disabled={pending || csv.trim().length === 0}
          onClick={() => onImport(csv)}
          className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
        >
          {pending ? t("timeline.importing") : t("timeline.importSubmit")}
        </button>
      </div>
    </OverlaySheet>
  );
}

function sourceLabel(t: (key: "timeline.sourceAuto" | "timeline.sourceManual" | "timeline.sourceImport") => string, source?: string) {
  if (source === "import") {
    return t("timeline.sourceImport");
  }
  if (source === "manual") {
    return t("timeline.sourceManual");
  }
  return t("timeline.sourceAuto");
}
