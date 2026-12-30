import { useMemo, useState } from "react";

import {
  completenessRuns,
  filterHistoryRange,
  linePath,
  rangeDelta,
  timePositions,
  timeTicks,
} from "../historyChart";
import { memberLabel, useI18n, type Locale, type MessageKey } from "../i18n";
import { formatDate, formatPercent, formatWholeSigned } from "../i18n/format";
import {
  openHoldings,
  shareOf,
  wealthBuckets,
  type WealthBucketId,
  type WealthTotals,
} from "../pillars";
import type { Dashboard, WealthHistory, WealthPoint } from "../types";
import { Money } from "./Money";
import { WealthActionMenu } from "./WealthActionMenu";
import { WealthGapsNote } from "./WealthGapsNote";

const BUCKET_COPY: Record<
  WealthBucketId,
  { title: MessageKey; subtitle: MessageKey; empty?: MessageKey }
> = {
  freeInvestments: { title: "wealthHome.freeTitle", subtitle: "wealthHome.freeSubtitle" },
  pillar3a: { title: "wealthHome.pillar3aTitle", subtitle: "wealthHome.pillar3aSubtitle" },
  pillar2: { title: "wealthHome.pillar2Title", subtitle: "wealthHome.pillar2Subtitle" },
  reserves: { title: "wealthHome.reservesTitle", subtitle: "wealthHome.reservesSubtitle" },
  property: {
    title: "wealthHome.propertyTitle",
    subtitle: "wealthHome.propertySubtitle",
    empty: "wealthHome.propertyEmpty",
  },
};

const BUCKET_COLOR: Record<WealthBucketId, string> = {
  freeInvestments: "var(--color-pine-fill)",
  pillar3a: "var(--color-geb)",
  pillar2: "var(--color-anl)",
  reserves: "var(--color-prop)",
  property: "var(--color-clay)",
};

type RangeKey = "1m" | "6m" | "1y" | "all";

export function WealthHome({
  dashboard,
  totals,
  wealth,
  monthlyOpen,
  monthLabel,
  onOpenBucket,
  onOpenPositions,
  onOpenHistory,
  onImport,
  onManual,
  onMonthly,
  initialDetailsOpen = false,
}: {
  dashboard: Dashboard;
  totals: WealthTotals;
  wealth: WealthHistory;
  monthlyOpen: boolean;
  monthLabel: string;
  onOpenBucket: (id: WealthBucketId) => void;
  onOpenPositions: () => void;
  onOpenHistory: () => void;
  onImport?: () => void;
  onManual?: () => void;
  onMonthly?: () => void;
  initialDetailsOpen?: boolean;
}) {
  const { t, locale } = useI18n();
  const [range, setRange] = useState<RangeKey>("all");
  const [detailsOpen, setDetailsOpen] = useState(initialDetailsOpen);
  const owners = dashboard.owners ?? [];
  const buckets = wealthBuckets(dashboard, totals);
  const visible = useMemo(() => filterHistoryRange(wealth.points, range), [wealth, range]);
  const monthPoints = useMemo(() => filterHistoryRange(wealth.points, "1m"), [wealth]);
  const monthChange = rangeDelta(monthPoints.length >= 2 ? monthPoints : wealth.points.slice(-2));
  const holdings = openHoldings(dashboard);
  const missing = dashboard.unpricedOpenCount;
  const asOf = dashboard.headline.pricesAsOf;

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <section className="rounded-[22px] border border-line bg-card p-4 sm:p-6">
        {totals.liabilityUnvalued ? (
          <p role="status" className="mb-4 rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
            {t("summary.liabilityUnvalued")}
          </p>
        ) : null}
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">{t("summary.netWorth")}</p>
            <p className="mt-2 font-serif text-4xl tracking-tight sm:text-5xl">
              <Money value={totals.totalWealth} whole withCurrency />
            </p>
            <div className="mt-3 flex flex-wrap items-center gap-2 text-sm">
              {monthChange ? (
                <span
                  className={`rounded-full px-2.5 py-1 text-xs font-semibold ${
                    monthChange.amount.startsWith("-") ? "bg-clay-soft text-clay" : "bg-pine-soft text-pine"
                  }`}
                >
                  {t("wealthHome.changeMonth", {
                    amount: `${t("common.chf")} ${formatWholeSigned(locale, monthChange.amount)}`,
                    percent: formatPercent(locale, monthChange.percent),
                  })}
                </span>
              ) : null}
              <span className="text-muted">
                {asOf ? t("wealthHome.pricesFrom", { date: formatDate(locale, asOf) }) : t("market.pricesAsOfMissing")}
              </span>
            </div>
          </div>
          <div className="flex flex-wrap items-center justify-end gap-2">
            {onImport && onManual && onMonthly ? (
              <WealthActionMenu onImport={onImport} onManual={onManual} onMonthly={onMonthly} />
            ) : null}
          <div role="group" aria-label={t("timeline.title")} className="flex rounded-full bg-sand p-1">
            {(
              [
                ["1m", "history.range1m"],
                ["6m", "history.range6m"],
                ["1y", "history.range1y"],
                ["all", "history.rangeAll"],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                aria-pressed={range === key}
                onClick={() => setRange(key)}
                className={`min-h-10 rounded-full px-3 py-1 text-xs font-semibold ${
                  range === key ? "bg-card text-ink shadow-sm" : "text-muted"
                }`}
              >
                {t(label)}
              </button>
            ))}
          </div>
          </div>
        </div>
        <AreaChart points={visible} emptyLabel={t("history.empty")} />
        <WealthGapsNote points={visible} gaps={wealth.gaps} />
        <AllocationBar buckets={buckets} total={totals.totalWealth} />
        <ul className="mt-2 divide-y divide-line/70">
          {buckets.map((bucket) => {
            const copy = BUCKET_COPY[bucket.id];
            const emptyProperty = bucket.id === "property" && (bucket.value === "0" || bucket.value === null);
            const share = shareOf(bucket.value, totals.totalWealth);
            return (
              <li key={bucket.id}>
                <button
                  type="button"
                  onClick={() => onOpenBucket(bucket.id)}
                  className="flex min-h-16 w-full items-center gap-3 py-3 text-left"
                >
                  <span
                    className="inline-flex h-10 w-10 shrink-0 items-center justify-center rounded-full bg-sand text-pine"
                    aria-hidden="true"
                  >
                    <BucketIcon id={bucket.id} />
                  </span>
                  <span className="min-w-0 flex-1">
                    <span className="block font-semibold text-ink">{t(copy.title)}</span>
                    <span className="block text-sm text-muted">
                      {emptyProperty && copy.empty ? t(copy.empty) : t(copy.subtitle)}
                    </span>
                  </span>
                  <span className="shrink-0 text-right">
                    <span className="block font-semibold">
                      {emptyProperty ? t("accountDrawer.notApplicable") : (
                        <>
                          <Money value={bucket.value} whole withCurrency />
                        </>
                      )}
                    </span>
                    <span className="block text-xs text-muted">
                      {emptyProperty || share === null
                        ? ""
                        : t("wealthHome.share", { value: formatPercent(locale, share).replace("%", "") })}
                    </span>
                  </span>
                  <span className="text-muted" aria-hidden="true">
                    ›
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
        <button
          type="button"
          aria-expanded={detailsOpen}
          onClick={() => setDetailsOpen((value) => !value)}
          className="mt-2 flex min-h-11 w-full items-center justify-between border-t border-line/70 pt-3 text-sm font-semibold text-ink"
        >
          <span>{t("wealthHome.details")}</span>
          <span className="text-lg leading-none text-muted" aria-hidden="true">
            {detailsOpen ? "˄" : "›"}
          </span>
        </button>
        {detailsOpen ? (
          <dl className="mt-3 grid gap-2 text-sm">
            <DetailRow label={t("summary.totalWealth")} value={totals.totalWealth} locale={locale} />
            <DetailRow label={t("summary.withoutPillar2")} value={totals.withoutPillar2} locale={locale} />
            <DetailRow label={t("summary.withoutPillar23a")} value={totals.withoutPillar2And3a} locale={locale} />
            <DetailRow label={t("summary.free")} value={totals.freeAvailable} locale={locale} />
            <DetailRow label={t("summary.tied")} value={totals.tiedPension} locale={locale} />
            <DetailRow label={t("pillars.freeTitle")} value={totals.freeAssets} locale={locale} />
            <DetailRow label={t("wealthHome.freeTitle")} value={buckets.find((bucket) => bucket.id === "freeInvestments")?.value ?? null} locale={locale} />
            <DetailRow label={t("wealthHome.reservesTitle")} value={buckets.find((bucket) => bucket.id === "reserves")?.value ?? null} locale={locale} />
            <DetailRow label={t("pillars.pillar3aTitle")} value={totals.pillar3a} locale={locale} />
            <DetailRow label={t("pillars.pillar2Title")} value={totals.pillar2} locale={locale} />
            {owners.length > 0 ? (
              <>
                <div className="mt-2 border-t border-line/70 pt-2 text-xs font-semibold uppercase tracking-[0.14em] text-muted">
                  {t("owners.title")}
                </div>
                {owners.map((owner) => (
                  <DetailRow
                    key={owner.ownerId}
                    label={memberLabel(locale, owner.name)}
                    value={owner.netWorth}
                    locale={locale}
                  />
                ))}
              </>
            ) : null}
          </dl>
        ) : null}
      </section>
      <div className="grid gap-3 md:grid-cols-2">
        <button
          type="button"
          onClick={onOpenPositions}
          className="flex min-h-20 items-center justify-between rounded-[22px] border border-line bg-card px-4 py-4 text-left"
        >
          <span>
            <span className="block font-serif text-xl tracking-tight">{t("wealthHome.positionsTitle")}</span>
            <span className="mt-1 block text-sm text-muted">
              {missing > 0
                ? t(missing === 1 ? "wealthHome.positionsMissing" : "wealthHome.positionsMissingMany", {
                    count: String(holdings.length),
                    missing: String(missing),
                  })
                : t("wealthHome.positionsCount", { count: String(holdings.length) })}
            </span>
          </span>
          <span className="text-muted" aria-hidden="true">
            ›
          </span>
        </button>
        <button
          type="button"
          onClick={onOpenHistory}
          className="flex min-h-20 items-center justify-between rounded-[22px] border border-line bg-card px-4 py-4 text-left"
        >
          <span>
            <span className="block font-serif text-xl tracking-tight">{t("wealthHome.historyTitle")}</span>
            <span className="mt-1 block text-sm text-muted">
              {monthlyOpen ? t("wealthHome.historyOpen", { month: monthLabel }) : t("wealthHome.historyIdle")}
            </span>
          </span>
          <span className="text-muted" aria-hidden="true">
            ›
          </span>
        </button>
      </div>
    </div>
  );
}

function DetailRow({
  label,
  value,
}: {
  label: string;
  value: string | null;
  locale: Locale;
}) {
  return (
    <div className="flex items-baseline justify-between gap-3">
      <dt className="text-muted">{label}</dt>
      <dd className="text-right">
        <Money value={value} withCurrency />
      </dd>
    </div>
  );
}

function AllocationBar({
  buckets,
  total,
}: {
  buckets: ReturnType<typeof wealthBuckets>;
  total: string | null;
}) {
  const whole = total === null ? 0 : Math.abs(Number(total));
  return (
    <div className="mt-4 flex h-2.5 overflow-hidden rounded-full bg-sand">
      {buckets.map((bucket) => {
        const width = whole > 0 && bucket.value ? (Math.max(0, Number(bucket.value)) / whole) * 100 : 0;
        return width > 0 ? (
          <span key={bucket.id} className="h-full" style={{ width: `${width}%`, background: BUCKET_COLOR[bucket.id] }} />
        ) : null;
      })}
    </div>
  );
}

function AreaChart({ points, emptyLabel }: { points: WealthPoint[]; emptyLabel: string }) {
  const { t } = useI18n();
  if (points.length < 2) {
    return (
      <div className="mt-6 flex h-40 items-center justify-center rounded-2xl bg-sand/40 px-4 text-center text-sm text-muted">
        {emptyLabel}
      </div>
    );
  }
  const width = 760;
  const height = 220;
  const values = points.map((point) => Number(point.totalNetWorth));
  const rawMin = Math.min(...values);
  const rawMax = Math.max(...values);
  const pad = (rawMax - rawMin) * 0.12 || 1;
  const min = rawMin - pad;
  const max = rawMax + pad;
  const span = max - min || 1;
  const positions = timePositions(points);
  const xAt = (index: number) => positions[index] * width;
  const yAt = (value: number) => 16 + (1 - (value - min) / span) * (height - 36);
  const area = `${linePath(values, xAt, yAt)} L${width} ${height} L0 ${height} Z`;
  const last = values.at(-1) ?? 0;
  const withYear = points[0].snapshotDate.slice(0, 4) !== points[points.length - 1].snapshotDate.slice(0, 4);
  const labels = timeTicks(points, 4).map((tick) => monthTick(t, tick.date, withYear));
  return (
    <div className="mt-4">
      <div className="relative">
        <svg viewBox={`0 0 ${width} ${height}`} preserveAspectRatio="none" className="block h-44 w-full sm:h-56" role="img">
          <path d={area} fill="var(--color-pine-fill)" opacity="0.22" />
          {completenessRuns(points).map((run) => (
            <path
              key={run.from}
              d={linePath(values, xAt, yAt, run.from, run.to)}
              fill="none"
              stroke="var(--color-pine-fill)"
              strokeWidth="2.5"
              vectorEffect="non-scaling-stroke"
              strokeDasharray={run.complete ? undefined : "6 6"}
            />
          ))}
        </svg>
        {/* Outside the drawing, because the drawing stretches and would flatten the dot. */}
        <span
          aria-hidden="true"
          className="absolute right-0 size-2.5 -translate-y-1/2 translate-x-1/2 rounded-full bg-pine-fill"
          style={{ top: `${(yAt(last) / height) * 100}%` }}
        />
      </div>
      <div className="mt-1 flex justify-between text-xs text-muted">
        {labels.map((label, index) => (
          <span key={index}>{label === labels[index - 1] ? "" : label}</span>
        ))}
      </div>
    </div>
  );
}

const MONTH_SHORT: MessageKey[] = [
  "projection.monthShort1",
  "projection.monthShort2",
  "projection.monthShort3",
  "projection.monthShort4",
  "projection.monthShort5",
  "projection.monthShort6",
  "projection.monthShort7",
  "projection.monthShort8",
  "projection.monthShort9",
  "projection.monthShort10",
  "projection.monthShort11",
  "projection.monthShort12",
];

function monthTick(t: (key: MessageKey) => string, iso: string, withYear: boolean): string {
  const key = MONTH_SHORT[Number(iso.slice(5, 7)) - 1];
  if (!key) {
    return "";
  }
  return withYear ? `${t(key)} ${iso.slice(0, 4)}` : t(key);
}

function BucketIcon({ id }: { id: WealthBucketId }) {
  if (id === "pillar3a") {
    return (
      <svg viewBox="0 0 24 24" className="h-5 w-5" fill="none" stroke="currentColor" strokeWidth="1.8">
        <path d="M12 4 5 8v8l7 4 7-4V8z" />
      </svg>
    );
  }
  if (id === "pillar2") {
    return (
      <svg viewBox="0 0 24 24" className="h-5 w-5" fill="none" stroke="currentColor" strokeWidth="1.8">
        <circle cx="12" cy="12" r="8" />
        <path d="M12 8v4l3 2" strokeLinecap="round" />
      </svg>
    );
  }
  if (id === "reserves") {
    return (
      <svg viewBox="0 0 24 24" className="h-5 w-5" fill="none" stroke="currentColor" strokeWidth="1.8">
        <rect x="3" y="7" width="18" height="12" rx="2" />
        <path d="M3 11h18" />
      </svg>
    );
  }
  if (id === "property") {
    return (
      <svg viewBox="0 0 24 24" className="h-5 w-5" fill="none" stroke="currentColor" strokeWidth="1.8">
        <path d="M4 11.5 12 5l8 6.5V20H4z" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" className="h-5 w-5" fill="none" stroke="currentColor" strokeWidth="1.8">
      <path d="M5 16 10 11l3 3 6-7" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}

