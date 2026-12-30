import { useEffect, useMemo, useRef, useState } from "react";

import { useI18n } from "../i18n";
import { formatAmount, formatMoney } from "../i18n/format";
import {
  clampHorizonYears,
  DEFAULT_PROJECTION_ASSUMPTIONS,
  projectWealth,
  QUICK_PROJECTION_HORIZON_YEARS,
  chartTickMonths,
  type ProjectionAssumptions,
  type ProjectionPoint,
  type ProjectionResult,
} from "../lib/projection";
import { pillar3aMaximum } from "../lib/pillar3a";
import {
  projectionAssumptionsAreDefault,
  readProjectionAssumptions,
  writeProjectionAssumptions,
  type LoadProjectionHorizon,
  type SaveProjectionHorizon,
} from "../projectionAssumptions";
import { projectionInputsForScope } from "../projectionInputs";
import type { CashflowView, Dashboard } from "../types";

const START_COLOR = "var(--color-muted)";
const CONTRIB_COLOR = "var(--color-anl)";
const RETURN_COLOR = "var(--color-pine)";

export function ProjectionBoard({
  dashboard,
  cashflow,
  personFilter = null,
  assumptionsOpen,
  onAssumptionsOpen,
  loadHorizon,
  saveHorizon,
}: {
  dashboard: Dashboard;
  cashflow: CashflowView | null;
  personFilter?: number | null;
  /** The board starts anew for each person, so the page remembers whether this section is open. */
  assumptionsOpen?: boolean;
  onAssumptionsOpen?: (open: boolean) => void;
  loadHorizon?: LoadProjectionHorizon;
  saveHorizon?: SaveProjectionHorizon;
}) {
  const { t, locale } = useI18n();
  const [assumptions, setAssumptions] = useState<ProjectionAssumptions>(() => readProjectionAssumptions(personFilter));

  useEffect(() => {
    writeProjectionAssumptions(personFilter, assumptions);
  }, [assumptions, personFilter]);

  const loadHorizonRef = useRef(loadHorizon);
  loadHorizonRef.current = loadHorizon;

  useEffect(() => {
    const load = loadHorizonRef.current;
    if (!load) {
      return;
    }
    let cancelled = false;
    void load()
      .then((stored) => {
        if (cancelled || !stored.persisted) {
          return;
        }
        const horizonYears = clampHorizonYears(stored.horizonYears);
        setAssumptions((current) =>
          current.horizonYears === horizonYears ? current : { ...current, horizonYears },
        );
      })
      .catch(() => {
        // Keep the local horizon when the ledger is unavailable.
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const scopeInputs = useMemo(
    () => projectionInputsForScope(dashboard, cashflow, personFilter),
    [dashboard, cashflow, personFilter],
  );
  const result = useMemo(() => projectWealth(scopeInputs, assumptions), [scopeInputs, assumptions]);
  const modified = !projectionAssumptionsAreDefault(assumptions);

  function updateAssumptions(patch: Partial<ProjectionAssumptions>) {
    setAssumptions((current) => {
      const next = { ...current, ...patch };
      if (patch.horizonYears !== undefined) {
        next.horizonYears = clampHorizonYears(patch.horizonYears);
        if (saveHorizon) {
          void saveHorizon(next.horizonYears).catch(() => {
            // Local storage still keeps the selected horizon.
          });
        }
      }
      return next;
    });
  }

  function resetAssumptions() {
    const defaults = { ...DEFAULT_PROJECTION_ASSUMPTIONS };
    setAssumptions(defaults);
    if (saveHorizon) {
      void saveHorizon(defaults.horizonYears).catch(() => {
        // Local storage still keeps the default horizon.
      });
    }
  }

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div>
        <h1 className="font-serif text-3xl tracking-tight text-ink">{t("projection.title")}</h1>
        <p className="mt-1 max-w-xl text-sm text-muted">{t("projection.subtitle")}</p>
      </div>

      {scopeInputs.incompleteWealth ? (
        <p role="status" className="rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
          {t("projection.incompleteWealth")}
        </p>
      ) : null}
      {personFilter !== null ? <p className="text-xs text-muted">{t("projection.jointHint")}</p> : null}

      <PlanningHero result={result} onHorizonChange={(horizonYears) => updateAssumptions({ horizonYears })} />

      <SavingsCalculator
        assumptions={assumptions}
        result={result}
        people={scopeInputs.pillar3aPersonCount}
        modified={modified}
        onChange={updateAssumptions}
        onReset={resetAssumptions}
      />

      <details
        open={assumptionsOpen}
        onToggle={(event) => onAssumptionsOpen?.(event.currentTarget.open)}
        className="rounded-[22px] border border-line bg-card p-4 sm:p-5"
      >
        <summary className="cursor-pointer font-serif text-xl tracking-tight">
          {t("projection.annualDetailsYears", { years: String(result.horizonYears) })}
        </summary>
        <YearTable result={result} />
      </details>
      <p className="sr-only">
        {t("projection.currency")} {formatAmount(locale, String(Math.round(endWealth(result))), 0)}
      </p>
    </div>
  );
}

function PlanningHero({
  result,
  onHorizonChange,
}: {
  result: ProjectionResult;
  onHorizonChange: (years: number) => void;
}) {
  const { t, locale } = useI18n();
  const [hover, setHover] = useState<number | null>(null);
  const end = result.points[result.points.length - 1];
  const start = result.points[0];
  const contributions = Math.max(0, end.totalContributed - start.totalWealth);
  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-6">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">
            {t("projection.wealthInYears", { years: String(result.horizonYears) })}
          </p>
          <p className="mt-2 font-serif text-4xl tracking-tight">
            {t("projection.currency")} {formatAmount(locale, String(Math.round(end.totalWealth)), 0)}
          </p>
          <p className="mt-2 text-sm text-muted">
            {t("projection.breakdown", {
              start: formatAmount(locale, String(Math.round(start.totalWealth)), 0),
              contrib: formatAmount(locale, String(Math.round(contributions)), 0),
              gain: formatAmount(locale, String(Math.round(end.returnEffect)), 0),
            })}
          </p>
        </div>
        <HorizonControls years={result.horizonYears} onChange={onHorizonChange} />
      </div>
      <p className="mt-3 text-xs text-muted">{t("projection.basis")}</p>
      <p className="sr-only">{t("projection.chartTitle")}</p>
      <ProjectionChart result={result} hover={hover} onHover={setHover} />
      <div className="mt-3 flex flex-wrap gap-4 text-xs text-muted">
        <span className="inline-flex items-center gap-2">
          <span className="h-2.5 w-2.5 rounded-sm" style={{ background: START_COLOR }} />
          {t("projection.startCapital")}
        </span>
        <span className="inline-flex items-center gap-2">
          <span className="h-2.5 w-2.5 rounded-sm" style={{ background: CONTRIB_COLOR }} />
          {t("projection.contributionsOnly")}
        </span>
        <span className="inline-flex items-center gap-2">
          <span className="h-2.5 w-2.5 rounded-sm" style={{ background: RETURN_COLOR }} />
          {t("projection.returnCompound")}
        </span>
      </div>
    </section>
  );
}

function SavingsCalculator({
  assumptions,
  result,
  people,
  modified,
  onChange,
  onReset,
}: {
  assumptions: ProjectionAssumptions;
  result: ProjectionResult;
  people: number;
  modified: boolean;
  onChange: (patch: Partial<ProjectionAssumptions>) => void;
  onReset: () => void;
}) {
  const { t, locale } = useI18n();
  const annualTotal =
    assumptions.monthlyCash * 12 +
    assumptions.monthlyInvestedFree * 12 +
    assumptions.pillar3aAnnual +
    assumptions.annualPillar2Contribution;
  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="font-serif text-xl tracking-tight">{t("projection.calculatorTitle")}</h2>
          <p className="mt-1 text-sm text-muted">{t("projection.calculatorHint")}</p>
        </div>
        {modified ? (
          <button type="button" onClick={onReset} className="text-xs font-semibold text-pine underline">
            {t("projection.reset")}
          </button>
        ) : (
          <span className="text-xs text-muted">{t("projection.reset")}</span>
        )}
      </div>
      <div className="mt-4 divide-y divide-line/70">
        <CalculatorRow
          color="var(--color-prop)"
          title={t("projection.cashSaveTitle")}
          hint={t("projection.cashSaveHint")}
          amount={assumptions.monthlyCash}
          amountSuffix={t("projection.perMonth")}
          rateLabel={t("projection.interest")}
          rate={assumptions.cashReturn}
          onAmount={(value) => onChange({ monthlyCash: value })}
          onRate={(value) => onChange({ cashReturn: value })}
        />
        <CalculatorRow
          color="var(--color-pine-fill)"
          title={t("projection.investedTitle")}
          hint={t("projection.investedHint")}
          amount={assumptions.monthlyInvestedFree}
          amountSuffix={t("projection.perMonth")}
          rateLabel={t("projection.returnShort")}
          rate={assumptions.investedFreeReturn}
          onAmount={(value) => onChange({ monthlyInvestedFree: value })}
          onRate={(value) => onChange({ investedFreeReturn: value })}
        />
        <Pillar3aRow
          amount={assumptions.pillar3aAnnual}
          rate={assumptions.pillar3aReturn}
          people={people}
          onAmount={(value) => onChange({ pillar3aAnnual: value })}
          onRate={(value) => onChange({ pillar3aReturn: value })}
        />
        <CalculatorRow
          color="var(--color-gold)"
          title={t("projection.pillar2Title")}
          hint={t("projection.pillar2Hint")}
          amount={assumptions.annualPillar2Contribution}
          amountSuffix={t("projection.perYear")}
          rateLabel={t("projection.interest")}
          rate={assumptions.pillar2Return}
          onAmount={(value) => onChange({ annualPillar2Contribution: value })}
          onRate={(value) => onChange({ pillar2Return: value })}
        />
      </div>
      {result.pillar3aExceedsCap ? (
        <p role="status" className="mt-3 text-xs text-muted">
          {t("projection.pillar3aCap", {
            cap: `${t("projection.currency")} ${formatMoney(locale, money(result.pillar3aAnnualCap))}`,
          })}
        </p>
      ) : null}
      <div className="mt-4 flex items-baseline justify-between gap-3 border-t border-line/70 pt-3 text-sm">
        <p className="text-muted">{t("projection.annualContributions")}</p>
        <p className="font-semibold">
          {t("projection.currency")} {formatMoney(locale, money(annualTotal))}
        </p>
      </div>
    </section>
  );
}

function CalculatorRow({
  color,
  title,
  hint,
  amount,
  amountSuffix,
  rateLabel,
  rate,
  onAmount,
  onRate,
}: {
  color: string;
  title: string;
  hint: string;
  amount: number;
  amountSuffix: string;
  rateLabel: string;
  rate: number;
  onAmount: (value: number) => void;
  onRate: (value: number) => void;
}) {
  const { t } = useI18n();
  return (
    <div className="grid gap-3 py-3 md:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)_auto] md:items-center">
      <div className="flex items-start gap-2">
        <span className="mt-1.5 h-2.5 w-2.5 shrink-0 rounded-full" style={{ background: color }} />
        <div>
          <p className="font-semibold">{title}</p>
          <p className="text-xs text-muted">{hint}</p>
        </div>
      </div>
      <label className="flex items-center gap-2 text-sm">
        <span className="sr-only">{title}</span>
        <NumberInput value={amount} onChange={onAmount} />
        <span className="text-xs text-muted">{amountSuffix}</span>
      </label>
      <label className="flex items-center gap-2 text-sm">
        <span className="text-muted">{rateLabel}</span>
        <NumberInput
          ariaLabel={`${title} ${rateLabel}`}
          value={roundInput(rate * 100)}
          onChange={(next) => onRate(next / 100)}
        />
        <span className="text-xs text-muted">{t("projection.percentPa")}</span>
      </label>
    </div>
  );
}

function Pillar3aRow({
  amount,
  rate,
  people,
  onAmount,
  onRate,
}: {
  amount: number;
  rate: number;
  people: number;
  onAmount: (value: number) => void;
  onRate: (value: number) => void;
}) {
  const { t, locale } = useI18n();
  const maximum = pillar3aMaximum(new Date().getFullYear());
  const presets = people > 1 ? [1, people] : [1];
  return (
    <div className="grid gap-3 py-3 md:grid-cols-[minmax(0,1.2fr)_minmax(0,1fr)_auto] md:items-center">
      <div className="flex items-start gap-2">
        <span className="mt-1.5 h-2.5 w-2.5 shrink-0 rounded-full" style={{ background: "var(--color-geb)" }} />
        <div>
          <p className="font-semibold">{t("projection.pillar3a")}</p>
          <p className="text-xs text-muted">
            {t("projection.pillar3aHint", { amount: formatMoney(locale, money(amount / 12)) })}
          </p>
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <label className="flex items-center gap-2 text-sm">
          <span className="sr-only">{t("projection.pillar3a")}</span>
          <NumberInput id="projection-pillar3a-annual" value={amount} onChange={onAmount} />
          <span className="text-xs text-muted">{t("projection.perYear")}</span>
        </label>
        {presets.map((count) => (
          <button
            key={count}
            type="button"
            onClick={() => onAmount(maximum * count)}
            className="min-h-8 whitespace-nowrap rounded-full border border-line bg-sand/60 px-2.5 py-1 text-[11px] font-semibold text-ink"
          >
            {t("projection.pillar3aMax", {
              count: String(count),
              amount: formatAmount(locale, String(maximum * count), 0),
            })}
          </button>
        ))}
      </div>
      <label className="flex items-center gap-2 text-sm">
        <span className="text-muted">{t("projection.returnShort")}</span>
        <NumberInput
          ariaLabel={`${t("projection.pillar3a")} ${t("projection.returnShort")}`}
          value={roundInput(rate * 100)}
          onChange={(next) => onRate(next / 100)}
        />
        <span className="text-xs text-muted">{t("projection.percentPa")}</span>
      </label>
    </div>
  );
}

function YearTable({ result }: { result: ProjectionResult }) {
  const { t, locale } = useI18n();
  const rows = [];
  for (let year = 0; year <= result.horizonYears; year += 1) {
    const point = result.points[Math.min(result.points.length - 1, year * 12)] ?? result.points[0];
    rows.push({ year, point });
  }
  return (
    <div className="mt-4 overflow-x-auto">
      <table className="w-full min-w-[720px] text-left text-sm">
        <thead className="text-xs uppercase tracking-[0.12em] text-muted">
          <tr>
            <th className="py-2 font-semibold">{t("projection.horizonYears")}</th>
            <th className="py-2 font-semibold">{t("projection.yearFree")}</th>
            <th className="py-2 font-semibold">{t("projection.year3a")}</th>
            <th className="py-2 font-semibold">{t("projection.year2")}</th>
            <th className="py-2 font-semibold">{t("projection.yearContrib")}</th>
            <th className="py-2 font-semibold">{t("projection.yearReturn")}</th>
            <th className="py-2 font-semibold">{t("projection.yearTotal")}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(({ year, point }) => (
            <tr key={year} className="border-t border-line/70">
              <td className="py-2">{year === 0 ? t("projection.today") : t("projection.yearOffset", { years: String(year) })}</td>
              <td className="py-2">
                {t("projection.currency")} {formatMoney(locale, money(point.cash + point.investedFree))}
              </td>
              <td className="py-2">
                {t("projection.currency")} {formatMoney(locale, money(point.pillar3a))}
              </td>
              <td className="py-2">
                {t("projection.currency")} {formatMoney(locale, money(point.pillar2))}
              </td>
              <td className="py-2">
                {t("projection.currency")} {formatMoney(locale, money(point.totalContributed))}
              </td>
              <td className="py-2 text-pine">
                {t("projection.currency")} {formatMoney(locale, money(point.returnEffect))}
              </td>
              <td className="py-2 font-semibold">
                {t("projection.currency")} {formatMoney(locale, money(point.totalWealth))}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function ProjectionChart({
  result,
  hover,
  onHover,
}: {
  result: ProjectionResult;
  hover: number | null;
  onHover: (month: number | null) => void;
}) {
  const { t, locale } = useI18n();
  const width = 640;
  const height = 280;
  const pad = { left: 52, right: 28, top: 16, bottom: 32 };
  const innerW = width - pad.left - pad.right;
  const innerH = height - pad.top - pad.bottom;
  const maxWealth = Math.max(...result.points.map((point) => point.totalWealth), 1);
  const horizonMonths = Math.max(result.horizonMonths, 1);
  const startWealth = result.points[0]?.totalWealth ?? 0;
  const x = (month: number) => pad.left + (month / horizonMonths) * innerW;
  const y = (value: number) => pad.top + innerH - (value / maxWealth) * innerH;
  const ticks = chartTickMonths(result.horizonYears);
  // The drawing scales with the page, so a wide page needs a smaller size.
  const axisText = "fill-muted text-[12px] lg:text-[7px]";
  const startArea = areaPath(result.points, x, y, () => 0, () => startWealth);
  const contributed = areaPath(
    result.points,
    x,
    y,
    () => startWealth,
    (point) => point.totalContributed,
  );
  const returns = areaPath(
    result.points,
    x,
    y,
    (point) => point.totalContributed,
    (point) => point.totalWealth,
  );
  const hoverPoint = hover === null ? null : result.points[hover];

  function select(clientX: number, rect: DOMRect) {
    const plotX = ((clientX - rect.left) / rect.width) * width - pad.left;
    const month = Math.round(Math.max(0, Math.min(1, plotX / innerW)) * horizonMonths);
    onHover(month);
  }

  return (
    <div className="relative mt-4 overflow-x-auto">
      <svg
        viewBox={`0 0 ${width} ${height}`}
        className="h-auto w-full min-w-[40rem]"
        role="img"
        aria-label={t("projection.chartTitle")}
        onPointerMove={(event) => select(event.clientX, event.currentTarget.getBoundingClientRect())}
        onPointerLeave={(event) => {
          if (event.pointerType === "mouse") {
            onHover(null);
          }
        }}
      >
        {[0, 0.25, 0.5, 0.75, 1].map((tick) => {
          const value = maxWealth * tick;
          return (
            <g key={tick}>
              <line
                x1={pad.left}
                x2={width - pad.right}
                y1={y(value)}
                y2={y(value)}
                stroke="var(--color-line)"
                strokeWidth="1"
              />
              <text x={pad.left - 6} y={y(value) + 3} textAnchor="end" className={axisText}>
                {formatCompact(value)}
              </text>
            </g>
          );
        })}
        <path d={startArea} fill={START_COLOR} opacity="0.9" />
        <path d={contributed} fill={CONTRIB_COLOR} opacity="0.85" />
        <path d={returns} fill={RETURN_COLOR} opacity="0.8" />
        {ticks.map((month) => (
          <g key={month}>
            <line
              x1={x(month)}
              x2={x(month)}
              y1={pad.top}
              y2={pad.top + innerH}
              stroke="var(--color-line)"
              strokeWidth="1"
              strokeOpacity="0.45"
            />
            <text
              x={x(month)}
              y={height - 10}
              textAnchor={month === 0 ? "start" : month === horizonMonths ? "end" : "middle"}
              className={axisText}
            >
              {month === 0 ? t("projection.today") : t("projection.yearOffset", { years: String(month / 12) })}
            </text>
          </g>
        ))}
        {hoverPoint ? (
          <line
            x1={x(hoverPoint.month)}
            x2={x(hoverPoint.month)}
            y1={pad.top}
            y2={pad.top + innerH}
            stroke="var(--color-ink)"
            strokeDasharray="3 3"
          />
        ) : null}
      </svg>
      {hoverPoint ? (
        <div className="pointer-events-none absolute right-2 top-2 rounded-xl border border-line bg-card px-3 py-2 text-xs shadow-sm">
          <p className="font-semibold">
            {hoverPoint.month === 0
              ? t("projection.today")
              : t("projection.yearOffset", { years: (hoverPoint.month / 12).toFixed(1) })}
          </p>
          <p>
            {t("projection.tooltipWealth")}: {t("projection.currency")} {formatMoney(locale, money(hoverPoint.totalWealth))}
          </p>
          <p>
            {t("projection.tooltipContributed")}: {t("projection.currency")}{" "}
            {formatMoney(locale, money(hoverPoint.totalContributed))}
          </p>
          <p>
            {t("projection.tooltipReturn")}: {t("projection.currency")} {formatMoney(locale, money(hoverPoint.returnEffect))}
          </p>
        </div>
      ) : (
        <p className="absolute right-3 top-2 text-xs font-semibold text-ink">
          {t("projection.currency")} {formatMoney(locale, money(endWealth(result)))}
        </p>
      )}
    </div>
  );
}

function HorizonControls({
  years,
  onChange,
}: {
  years: number;
  onChange: (years: number) => void;
}) {
  const { t } = useI18n();
  return (
    <div
      role="group"
      aria-label={t("projection.horizon")}
      className="flex max-w-full gap-1 overflow-x-auto rounded-full bg-sand p-1"
    >
      {QUICK_PROJECTION_HORIZON_YEARS.map((value) => (
        <button
          key={value}
          type="button"
          aria-pressed={years === value}
          onClick={() => onChange(value)}
          className={`min-h-10 shrink-0 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
            years === value ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
          }`}
        >
          {t("projection.horizonQuick", { years: String(value) })}
        </button>
      ))}
    </div>
  );
}

function NumberInput({
  id,
  value,
  onChange,
  ariaLabel,
}: {
  id?: string;
  value: number;
  onChange: (value: number) => void;
  ariaLabel?: string;
}) {
  const [draft, setDraft] = useState(String(roundInput(value)));
  useEffect(() => {
    setDraft(String(roundInput(value)));
  }, [value]);
  return (
    <input
      id={id}
      type="number"
      inputMode="decimal"
      step="any"
      aria-label={ariaLabel}
      value={draft}
      onChange={(event) => {
        const next = event.target.value;
        setDraft(next);
        const parsed = Number(next);
        if (Number.isFinite(parsed)) {
          onChange(parsed);
        }
      }}
      className="min-h-10 w-24 rounded-xl border border-line bg-card px-2 py-1 text-sm text-ink"
    />
  );
}

function areaPath(
  points: ProjectionPoint[],
  x: (month: number) => number,
  y: (value: number) => number,
  lower: (point: ProjectionPoint) => number,
  upper: (point: ProjectionPoint) => number,
): string {
  if (points.length === 0) {
    return "";
  }
  const top = points.map((point, index) => `${index === 0 ? "M" : "L"} ${x(point.month)} ${y(upper(point))}`);
  const bottom = [...points]
    .reverse()
    .map((point) => `L ${x(point.month)} ${y(lower(point))}`);
  return `${top.join(" ")} ${bottom.join(" ")} Z`;
}

function money(value: number): string {
  return Number.isFinite(value) ? value.toFixed(2) : "0.00";
}

function endWealth(result: ProjectionResult): number {
  return result.points[result.points.length - 1]?.totalWealth ?? 0;
}

function roundInput(value: number): number {
  return Math.round(value * 1000) / 1000;
}

function formatCompact(value: number): string {
  if (value >= 1_000_000) {
    return `${(value / 1_000_000).toFixed(1)}m`;
  }
  if (value >= 1_000) {
    return `${Math.round(value / 1_000)}k`;
  }
  return String(Math.round(value));
}
