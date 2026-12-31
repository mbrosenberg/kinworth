import { useEffect, useMemo, useState, type ReactNode } from "react";

import { useI18n, type Locale, type MessageKey } from "../i18n";
import { formatAmount, formatMonth } from "../i18n/format";
import {
  affordabilityPath,
  MAX_AFFORDABLE_YEARS,
  monthsUntilAffordable,
  wealthAfterPurchase,
} from "../lib/affordabilityPath";
import {
  calculateMortgage,
  DEFAULT_MORTGAGE_ASSUMPTIONS,
  evaluatePurchasePrice,
  type AffordabilityVerdict,
  type EquityVerdict,
  type LimitingFactor,
  type MortgageAssumptions,
  type MortgageScenario,
} from "../lib/mortgage";
import {
  assumptionsAreDefault,
  readMortgageAssumptions,
  writeMortgageAssumptions,
} from "../mortgageAssumptions";
import { readDesiredPurchasePrice, writeDesiredPurchasePrice } from "../mortgageDesiredPrice";
import { mortgageInputsForScope, type MortgageScopeInputs } from "../mortgageInputs";
import { monthlySavingForScope, type MonthlySaving } from "../savingPlan";
import { todayLocalIso } from "../timezone";
import type { CashflowView, Dashboard } from "../types";
import { Chart, dateAxis } from "./Chart";
import { NumberInput } from "./NumberInput";

const EQUITY_COLOR = "var(--color-pine-fill)";
const MORTGAGE_COLOR = "var(--color-muted)";
const PATH_MONTHS = 60;
const PRICE_STEP = 5_000;

type PillTone = "ok" | "warn" | "bad";

const AFFORDABILITY_PILLS: Record<AffordabilityVerdict, { tone: PillTone; label: MessageKey }> = {
  affordable: { tone: "ok", label: "mortgage.affordablePill" },
  tight: { tone: "warn", label: "mortgage.tightAffordability" },
  exceeded: { tone: "bad", label: "mortgage.notAffordablePill" },
  unknown: { tone: "warn", label: "mortgage.unknownAffordability" },
};

const EQUITY_PILLS: Record<EquityVerdict, { tone: PillTone; label: MessageKey }> = {
  covered: { tone: "ok", label: "mortgage.equityCoveredPill" },
  tight: { tone: "warn", label: "mortgage.equityTightPill" },
  short: { tone: "bad", label: "mortgage.equityShortPill" },
  hard_short: { tone: "bad", label: "mortgage.equityHardPill" },
};

export function MortgageBoard({
  dashboard,
  cashflow,
  personFilter = null,
  assumptionsOpen,
  onAssumptionsOpen,
}: {
  dashboard: Dashboard;
  cashflow: CashflowView | null;
  personFilter?: number | null;
  /** The board starts anew for each person, so the page remembers whether this section is open. */
  assumptionsOpen?: boolean;
  onAssumptionsOpen?: (open: boolean) => void;
}) {
  const { t, locale } = useI18n();
  const [assumptions, setAssumptions] = useState<MortgageAssumptions>(() => readMortgageAssumptions());
  const [desiredPrice, setDesiredPrice] = useState<number | null>(() => readDesiredPurchasePrice(personFilter));

  useEffect(() => {
    writeMortgageAssumptions(assumptions);
  }, [assumptions]);

  const scopeInputs = useMemo(
    () => mortgageInputsForScope(dashboard, cashflow, personFilter),
    [dashboard, cashflow, personFilter],
  );
  const result = useMemo(() => calculateMortgage(scopeInputs, assumptions), [scopeInputs, assumptions]);
  const maxPrice = result.maxLtv.maxPurchasePrice;
  const checkedPrice = desiredPrice ?? Math.floor(maxPrice);
  const desired = useMemo(
    () => evaluatePurchasePrice(scopeInputs, assumptions, checkedPrice),
    [scopeInputs, assumptions, checkedPrice],
  );
  const saving = useMemo(
    () => monthlySavingForScope(dashboard, cashflow, personFilter),
    [dashboard, cashflow, personFilter],
  );
  const possibleIn = useMemo(
    () => (scopeInputs.missingIncome ? null : monthsUntilAffordable(scopeInputs, assumptions, saving, checkedPrice)),
    [scopeInputs, assumptions, saving, checkedPrice],
  );
  const modified = !assumptionsAreDefault(assumptions);

  function updateDesiredPrice(price: number | null) {
    setDesiredPrice(price);
    writeDesiredPurchasePrice(personFilter, price);
  }

  function updateAssumptions(patch: Partial<MortgageAssumptions>) {
    setAssumptions((current) => ({ ...current, ...patch }));
  }

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div>
        <h1 className="font-serif text-3xl tracking-tight text-ink">{t("mortgage.title")}</h1>
        <p className="mt-1 max-w-xl text-sm text-muted">{t("mortgage.subtitle")}</p>
      </div>

      {scopeInputs.missingIncome ? (
        <p role="status" className="rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
          {t("mortgage.missingIncome")}
        </p>
      ) : null}
      {result.maxLtv.maxPurchasePrice <= 0 && !scopeInputs.missingIncome ? (
        <p role="status" className="rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
          {t("mortgage.missingEquity")}
        </p>
      ) : null}
      {scopeInputs.incompleteWealth ? (
        <p role="status" className="rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
          {t("mortgage.incompleteWealth")}
        </p>
      ) : null}
      {personFilter !== null ? <p className="text-xs text-muted">{t("mortgage.jointHint")}</p> : null}

      <div className="grid gap-4 lg:grid-cols-2">
        <TodayCard
          scenario={result.maxLtv}
          left={wealthAfterPurchase(scopeInputs, assumptions, result.maxLtv)}
        />
        <FundsCard inputs={scopeInputs} assumptions={assumptions} onChange={updateAssumptions} />
        <DesiredPriceCard
          price={checkedPrice}
          maxPrice={maxPrice}
          scenario={desired}
          left={wealthAfterPurchase(scopeInputs, assumptions, desired)}
          possibleIn={possibleIn}
          incomeKnown={!scopeInputs.missingIncome}
          onPrice={updateDesiredPrice}
        />
        <PathCard inputs={scopeInputs} assumptions={assumptions} saving={saving} price={checkedPrice} />
      </div>

      <FinancingCard
        price={checkedPrice}
        scenario={desired}
        inputs={scopeInputs}
        assumptions={assumptions}
      />

      <details
        open={assumptionsOpen}
        onToggle={(event) => onAssumptionsOpen?.(event.currentTarget.open)}
        className="rounded-[22px] border border-line bg-card p-4 sm:p-5"
      >
        <summary className="cursor-pointer">
          <span className="font-serif text-xl tracking-tight">{t("mortgage.adjustAssumptions")}</span>
          <span className="mt-1 block text-sm text-muted">
            {t("mortgage.assumptionsSummary", {
              rate: formatAmount(locale, String(assumptions.calculatoryInterestRate * 100), 0),
            })}
          </span>
        </summary>
        <AssumptionsPanel
          inputs={scopeInputs}
          assumptions={assumptions}
          scenario={desired}
          firstOnly={result.firstOnly}
          maxLtv={result.maxLtv}
          modified={modified}
          onChange={updateAssumptions}
          onReset={() => setAssumptions({ ...DEFAULT_MORTGAGE_ASSUMPTIONS })}
        />
      </details>
    </div>
  );
}

/** The highest price today, what it is made of, and what it means for the household. */
function TodayCard({ scenario, left }: { scenario: MortgageScenario; left: number }) {
  const { t, locale } = useI18n();
  const price = scenario.maxPurchasePrice;
  const equityPct = price > 0 ? (scenario.equityInProperty / price) * 100 : 0;
  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-6">
      <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">{t("mortgage.todayTitle")}</p>
      <p className="mt-3 text-sm text-muted">{t("mortgage.maxPriceToday")}</p>
      <p className="mt-2 font-serif text-4xl tracking-tight sm:text-5xl">
        {t("mortgage.currency")} {formatWhole(locale, Math.floor(price))}
      </p>
      <p className="mt-2 text-sm text-muted">
        {t("mortgage.limitedBy", { factor: limitingLabel(t, scenario.limitingFactor) })}
      </p>
      <PriceBar equityPct={equityPct} />
      <dl className="mt-3 flex justify-between gap-3 text-sm">
        <Figure label={t("mortgage.ownMoney")} value={scenario.equityInProperty} />
        <Figure label={t("mortgage.mortgagePart")} value={scenario.mortgageTotal} right />
      </dl>
      <dl className="mt-4 grid grid-cols-2 gap-3 border-t border-line/70 pt-4 text-sm">
        <Figure
          label={t("mortgage.monthlyCost")}
          value={scenario.realisticMonthly}
          hint={t("mortgage.monthlyCostHint")}
          large
        />
        <Figure label={t("mortgage.leftAfter")} value={left} hint={t("mortgage.leftAfterHint")} large />
      </dl>
    </section>
  );
}

function PriceBar({ equityPct }: { equityPct: number }) {
  return (
    <div className="mt-4 flex h-4 overflow-hidden rounded-full bg-sand">
      {equityPct > 0 ? <span className="h-full" style={{ width: `${equityPct}%`, background: EQUITY_COLOR }} /> : null}
      {equityPct > 0 ? (
        <span className="h-full" style={{ width: `${Math.max(0, 100 - equityPct)}%`, background: MORTGAGE_COLOR }} />
      ) : null}
    </div>
  );
}

function Figure({
  label,
  value,
  hint,
  large = false,
  right = false,
}: {
  label: string;
  value: number;
  hint?: string;
  large?: boolean;
  right?: boolean;
}) {
  const { t, locale } = useI18n();
  return (
    <div className={right ? "text-right" : undefined}>
      <dt className="text-xs text-muted">{label}</dt>
      <dd className={large ? "font-serif text-2xl tracking-tight" : "font-semibold"}>
        {t("mortgage.currency")} {formatWhole(locale, value)}
      </dd>
      {hint ? <dd className="text-xs text-muted">{hint}</dd> : null}
    </div>
  );
}

/** Which money goes into the purchase. Every change recalculates the whole page. */
function FundsCard({
  inputs,
  assumptions,
  onChange,
}: {
  inputs: MortgageScopeInputs;
  assumptions: MortgageAssumptions;
  onChange: (patch: Partial<MortgageAssumptions>) => void;
}) {
  const { t } = useI18n();
  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-6">
      <h2 className="font-serif text-xl tracking-tight">{t("mortgage.fundsTitle")}</h2>
      <dl className="mt-3 divide-y divide-line/70 text-sm">
        <FundRow label={t("mortgage.fundsFree")} hint={t("mortgage.fundsFreeHint")} value={inputs.freeWealth} />
        <FundRow
          label={t("mortgage.pillar3a")}
          hint={t("mortgage.fundsPillar3aHint")}
          value={inputs.pillar3a}
          toggle={
            <Toggle
              pressed={assumptions.includePillar3a}
              label={t("mortgage.pillar3a")}
              onToggle={() => onChange({ includePillar3a: !assumptions.includePillar3a })}
            />
          }
        />
        <FundRow
          label={t("mortgage.pillar2")}
          hint={t("mortgage.fundsPillar2Hint")}
          value={inputs.pillar2}
          toggle={
            <Toggle
              pressed={assumptions.includePillar2}
              label={t("mortgage.pillar2")}
              onToggle={() => onChange({ includePillar2: !assumptions.includePillar2 })}
            />
          }
        />
      </dl>
      {assumptions.includePillar2 ? (
        <div role="group" aria-label={t("mortgage.pillar2")} className="flex rounded-full bg-sand p-1">
          <ScopeButton
            pressed={assumptions.pillar2Mode === "withdrawal"}
            label={t("mortgage.withdrawal")}
            onClick={() => onChange({ pillar2Mode: "withdrawal" })}
          />
          <ScopeButton
            pressed={assumptions.pillar2Mode === "pledge"}
            label={t("mortgage.pledge")}
            onClick={() => onChange({ pillar2Mode: "pledge" })}
          />
        </div>
      ) : null}
      <label className="mt-4 flex items-center justify-between gap-3 text-sm">
        <span>{t("mortgage.liquidityReserve")}</span>
        <span className="flex items-center gap-2">
          <span className="text-muted">{t("mortgage.currency")}</span>
          <NumberInput
            className="w-32 text-right"
            value={assumptions.liquidityReserve}
            onChange={(value) => onChange({ liquidityReserve: value })}
          />
        </span>
      </label>
      <p className="mt-4 text-xs text-muted">{t("mortgage.taxHint")}</p>
    </section>
  );
}

/** The maximum price of the next years, next to the desired price. */
function PathCard({
  inputs,
  assumptions,
  saving,
  price,
}: {
  inputs: MortgageScopeInputs;
  assumptions: MortgageAssumptions;
  saving: MonthlySaving;
  price: number;
}) {
  const { t, locale } = useI18n();
  const perMonth = saving.freeWealth + saving.pillar3a + saving.pillar2;
  const path = useMemo(() => {
    const points = affordabilityPath(inputs, assumptions, saving, PATH_MONTHS);
    const today = todayLocalIso();
    const dates = points.map((point) => monthAfter(today, point.month));
    return { points, dates, values: points.map((point) => point.maxPrice), axis: dateAxis(locale, dates) };
  }, [inputs, assumptions, saving, locale]);
  const lines = useMemo(
    () => [{ key: "desired", values: path.points.map(() => price), color: "var(--color-ink)", dashed: true }],
    [path, price],
  );
  const amount = (value: number) => `${t("mortgage.currency")} ${formatWhole(locale, value)}`;
  return (
    <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-6">
      <h2 className="font-serif text-xl tracking-tight">{t("mortgage.pathTitle")}</h2>
      {perMonth > 0 && !inputs.missingIncome ? (
        <>
          <p className="mt-1 text-sm text-muted">
            {t("mortgage.pathSaving", { value: formatWhole(locale, perMonth) })}
          </p>
          <Chart
            compact
            label={t("mortgage.pathTitle")}
            values={path.values}
            lines={lines}
            positions={path.axis.positions}
            ticks={path.axis.ticks}
            reading={(index) => ({
              title: formatMonth(locale, path.dates[index]),
              rows: [
                { label: t("mortgage.rowPrice"), value: amount(path.points[index].maxPrice) },
                { label: t("mortgage.pathEquity"), value: amount(path.points[index].equity) },
              ],
            })}
            legend={[
              { label: t("mortgage.rowPrice"), color: "var(--color-pine)", kind: "line" },
              { label: t("mortgage.pathDesired"), color: "var(--color-ink)", kind: "dashed" },
            ]}
          />
        </>
      ) : (
        <p className="mt-2 text-sm text-muted">
          {t(inputs.missingIncome ? "mortgage.missingIncome" : "mortgage.pathNoSaving")}
        </p>
      )}
      {saving.incomplete ? <p className="mt-2 text-xs text-gold">{t("mortgage.pathIncomplete")}</p> : null}
    </section>
  );
}

function DesiredPriceCard({
  price,
  maxPrice,
  scenario,
  left,
  possibleIn,
  incomeKnown,
  onPrice,
}: {
  price: number;
  maxPrice: number;
  scenario: MortgageScenario;
  left: number;
  /** Months until the price is possible, or `null` when saving alone does not get there. */
  possibleIn: number | null;
  incomeKnown: boolean;
  /** `null` follows the maximum purchase price again. */
  onPrice: (value: number | null) => void;
}) {
  const { t, locale } = useI18n();
  const affordabilityPct = scenario.affordabilityRatio * 100;
  const [draft, setDraft] = useState(formatWhole(locale, price));
  const [editing, setEditing] = useState(false);
  const slider = priceRange(maxPrice, price);
  const possible =
    possibleIn === null
      ? t("mortgage.possibleNever", { years: String(MAX_AFFORDABLE_YEARS) })
      : possibleIn === 0
        ? t("mortgage.possibleToday")
        : formatMonth(locale, monthAfter(todayLocalIso(), possibleIn));
  useEffect(() => {
    if (!editing) {
      setDraft(formatWhole(locale, price));
    }
  }, [price, locale, editing]);

  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-6">
      <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">{t("mortgage.desiredTitle")}</p>
      <label className="mt-3 flex min-h-14 items-center gap-2 rounded-2xl border border-line bg-sand/40 px-3">
        <span className="text-sm text-muted">{t("mortgage.currency")}</span>
        <input
          type="text"
          inputMode="decimal"
          aria-label={t("mortgage.desiredPrice")}
          value={draft}
          onFocus={() => {
            setEditing(true);
            setDraft(String(Math.round(price)));
          }}
          onBlur={() => {
            setEditing(false);
            setDraft(formatWhole(locale, price));
          }}
          onChange={(event) => {
            const next = event.target.value.replace(/'/g, "");
            setDraft(next);
            const parsed = Number(next);
            if (next.trim() === "") {
              onPrice(null);
            } else if (Number.isFinite(parsed)) {
              onPrice(Math.max(0, parsed));
            }
          }}
          className="min-h-12 w-full bg-transparent font-serif text-3xl tracking-tight text-ink outline-none"
        />
        <span className="shrink-0 text-sm text-muted">{t("mortgage.desiredPrice")}</span>
      </label>
      <input
        type="range"
        aria-label={t("mortgage.desiredPrice")}
        min={slider.min}
        max={slider.max}
        step={PRICE_STEP}
        value={price}
        onChange={(event) => onPrice(Number(event.target.value))}
        className="mt-4 w-full accent-pine-fill"
      />
      <div className="mt-3 flex flex-wrap gap-2">
        <StatusPill
          tone={AFFORDABILITY_PILLS[scenario.affordability].tone}
          label={t(AFFORDABILITY_PILLS[scenario.affordability].label, {
            value: formatAmount(locale, affordabilityPct.toFixed(1), 1),
          })}
        />
        <StatusPill
          tone={EQUITY_PILLS[scenario.equity].tone}
          label={t(EQUITY_PILLS[scenario.equity].label, {
            value: formatAmount(locale, (scenario.securedShare * 100).toFixed(1), 1),
          })}
        />
      </div>
      <p className="mt-3 text-sm text-muted">
        {t("mortgage.mortgageAndEquity", {
          mortgage: formatWhole(locale, scenario.mortgageTotal),
          equity: formatWhole(locale, scenario.equityInProperty),
        })}
      </p>
      <dl className="mt-4 grid gap-2 border-t border-line/70 pt-4 text-sm">
        {incomeKnown ? <DetailRow label={t("mortgage.possibleFrom")} value={possible} /> : null}
        <DetailRow
          label={t("mortgage.monthlyCost")}
          value={`${t("mortgage.currency")} ${formatWhole(locale, scenario.realisticMonthly)}`}
        />
        <DetailRow label={t("mortgage.leftAfter")} value={`${t("mortgage.currency")} ${formatWhole(locale, left)}`} />
      </dl>
    </section>
  );
}

function FinancingCard({
  price,
  scenario,
  inputs,
  assumptions,
}: {
  price: number;
  scenario: MortgageScenario;
  inputs: MortgageScopeInputs;
  assumptions: MortgageAssumptions;
}) {
  const { t, locale } = useI18n();
  const equityPct = price > 0 ? (scenario.equityInProperty / price) * 100 : 0;
  const mortgagePct = price > 0 ? (scenario.mortgageTotal / price) * 100 : 0;
  const sources = equitySources(scenario, inputs, assumptions, t, locale);
  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <div className="flex items-baseline justify-between gap-3">
        <h2 className="font-serif text-xl tracking-tight">{t("mortgage.financingTitle")}</h2>
        <p className="text-sm text-muted">
          {t("mortgage.currency")} {formatWhole(locale, price)}
        </p>
      </div>
      <PriceBar equityPct={equityPct} />
      <div className="mt-3 flex flex-wrap justify-between gap-2 text-sm">
        <p className="inline-flex items-center gap-2">
          <span className="h-2.5 w-2.5 rounded-full" style={{ background: EQUITY_COLOR }} />
          {t("mortgage.equityShare", {
            value: formatWhole(locale, scenario.equityInProperty),
            percent: formatAmount(locale, equityPct.toFixed(1), 1),
          })}
        </p>
        <p className="inline-flex items-center gap-2 text-muted">
          <span className="h-2.5 w-2.5 rounded-full" style={{ background: MORTGAGE_COLOR }} />
          {t("mortgage.mortgageShare", {
            value: formatWhole(locale, scenario.mortgageTotal),
            percent: formatAmount(locale, mortgagePct.toFixed(1), 1),
          })}
        </p>
      </div>
      <p className="mt-4 text-xs font-semibold uppercase tracking-[0.14em] text-muted">
        {t("mortgage.equityBySource", { costs: formatWhole(locale, scenario.sideCosts) })}
      </p>
      <ul className="mt-2 flex flex-wrap gap-3 text-sm">
        {sources.map((source) => (
          <li key={source.key} className="inline-flex items-center gap-2">
            <span className="h-2.5 w-2.5 rounded-full" style={{ background: source.color }} />
            {source.label}
          </li>
        ))}
      </ul>
    </section>
  );
}

function AssumptionsPanel({
  inputs,
  assumptions,
  scenario,
  firstOnly,
  maxLtv,
  modified,
  onChange,
  onReset,
}: {
  inputs: MortgageScopeInputs;
  assumptions: MortgageAssumptions;
  scenario: MortgageScenario;
  firstOnly: MortgageScenario;
  maxLtv: MortgageScenario;
  modified: boolean;
  onChange: (patch: Partial<MortgageAssumptions>) => void;
  onReset: () => void;
}) {
  const { t, locale } = useI18n();
  return (
    <div className="mt-4 grid gap-4">
      {modified ? (
        <button type="button" onClick={onReset} className="justify-self-end text-xs font-semibold text-pine underline">
          {t("mortgage.reset")}
        </button>
      ) : null}
      <dl className="text-sm">
        <FundRow label={t("mortgage.income")} value={inputs.grossAnnualIncome} />
      </dl>
      <div className="grid grid-cols-2 gap-2">
        <NumberField
          label={t("mortgage.sideCosts")}
          value={assumptions.sideCostRate * 100}
          onChange={(value) => onChange({ sideCostRate: value / 100 })}
        />
        <NumberField
          label={t("mortgage.marketRate")}
          value={assumptions.marketInterestRate * 100}
          onChange={(value) => onChange({ marketInterestRate: value / 100 })}
        />
        <NumberField
          label={t("mortgage.calculatoryRate")}
          value={assumptions.calculatoryInterestRate * 100}
          onChange={(value) => onChange({ calculatoryInterestRate: value / 100 })}
        />
        <NumberField
          label={t("mortgage.maintenance")}
          value={assumptions.maintenanceRate * 100}
          onChange={(value) => onChange({ maintenanceRate: value / 100 })}
        />
        <NumberField
          label={t("mortgage.amortization")}
          value={assumptions.amortizationYears}
          onChange={(value) => onChange({ amortizationYears: value })}
        />
        <NumberField
          label={t("mortgage.withdrawalTax")}
          value={assumptions.withdrawalTaxRate * 100}
          onChange={(value) => onChange({ withdrawalTaxRate: value / 100 })}
        />
      </div>
      <dl className="grid gap-2 rounded-2xl bg-sand/40 p-3 text-sm">
        <DetailRow label={t("mortgage.kpiMortgage")} value={`${t("mortgage.currency")} ${formatMoneySafe(locale, scenario.mortgageTotal)}`} />
        <DetailRow
          label={t("mortgage.kpiRealistic")}
          value={`${t("mortgage.currency")} ${formatMoneySafe(locale, scenario.realisticMonthly)}`}
        />
        <DetailRow
          label={t("mortgage.kpiCalculatory")}
          value={`${t("mortgage.currency")} ${formatMoneySafe(locale, scenario.calculatoryMonthly)}`}
        />
        <DetailRow label={t("mortgage.rowPrice")} value={`${t("mortgage.currency")} ${formatWhole(locale, maxLtv.maxPurchasePrice)}`} />
        <DetailRow
          label={t("mortgage.firstOnlyRef")}
          value={`${t("mortgage.currency")} ${formatWhole(locale, firstOnly.maxPurchasePrice)}`}
        />
      </dl>
    </div>
  );
}

function equitySources(
  scenario: MortgageScenario,
  inputs: MortgageScopeInputs,
  assumptions: MortgageAssumptions,
  t: (key: MessageKey, vars?: Record<string, string>) => string,
  locale: Locale,
): Array<{ key: string; label: string; color: string }> {
  const needed = Math.max(0, scenario.equityInProperty + scenario.sideCosts);
  let remaining = needed;
  const freeUsed = Math.min(Math.max(0, inputs.freeWealth - assumptions.liquidityReserve), remaining);
  remaining -= freeUsed;
  const pillar3aUsed = assumptions.includePillar3a ? Math.min(inputs.pillar3a, remaining) : 0;
  remaining -= pillar3aUsed;
  const pledged = assumptions.pillar2Mode === "pledge";
  const pillar2Used = pledged ? scenario.pledgedPillar2Used : Math.min(inputs.pillar2, remaining);
  const rows = [
    {
      key: "free",
      label: t("mortgage.sourceFree", { value: formatWhole(locale, freeUsed) }),
      color: "var(--color-pine-fill)",
    },
  ];
  if (assumptions.includePillar3a) {
    rows.push({
      key: "3a",
      label: t("mortgage.sourcePillar3a", { value: formatWhole(locale, pillar3aUsed) }),
      color: "var(--color-geb)",
    });
  }
  if (assumptions.includePillar2) {
    rows.push({
      key: "2",
      label: t(pledged ? "mortgage.sourcePillar2Pledged" : "mortgage.sourcePillar2", { value: formatWhole(locale, pillar2Used) }),
      color: "var(--color-gold)",
    });
  }
  return rows;
}

function StatusPill({ tone, label }: { tone: PillTone; label: string }) {
  const classes =
    tone === "ok"
      ? "bg-pine-soft text-pine"
      : tone === "warn"
        ? "bg-gold-soft text-gold"
        : "bg-clay-soft text-clay";
  return (
    <span className={`inline-flex items-center gap-2 rounded-full px-3 py-1 text-xs font-semibold ${classes}`}>
      <span aria-hidden="true">{tone === "ok" ? "✓" : "!"}</span>
      {label}
    </span>
  );
}

function FundRow({
  label,
  hint,
  value,
  toggle,
}: {
  label: string;
  hint?: string;
  value: number;
  toggle?: ReactNode;
}) {
  const { t, locale } = useI18n();
  return (
    <div className="flex items-center justify-between gap-3 py-3">
      <div className="flex items-center gap-3">
        {toggle}
        <dt>
          {label}
          {hint ? <span className="block text-xs text-muted">{hint}</span> : null}
        </dt>
      </div>
      <dd className="whitespace-nowrap">
        {t("mortgage.currency")} {formatMoneySafe(locale, value)}
      </dd>
    </div>
  );
}

function DetailRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-3">
      <dt className="text-muted">{label}</dt>
      <dd className="font-medium">{value}</dd>
    </div>
  );
}

function Toggle({
  pressed,
  label,
  onToggle,
}: {
  pressed: boolean;
  label: string;
  onToggle: () => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={pressed}
      aria-label={label}
      onClick={onToggle}
      className="inline-flex shrink-0 items-center justify-center"
    >
      {/* Touch screens give every button a larger area, so the switch itself is drawn inside. */}
      <span className={`relative block h-6 w-10 rounded-full transition ${pressed ? "bg-pine-fill" : "bg-line"}`}>
        <span
          className={`absolute top-0.5 h-5 w-5 rounded-full bg-card shadow-sm transition ${
            pressed ? "left-[18px]" : "left-0.5"
          }`}
        />
      </span>
    </button>
  );
}

function NumberField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: number;
  onChange: (value: number) => void;
}) {
  return (
    <label className="grid gap-1 text-xs text-muted">
      {label}
      <NumberInput value={value} onChange={onChange} />
    </label>
  );
}

function ScopeButton({
  pressed,
  label,
  onClick,
}: {
  pressed: boolean;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={`min-h-10 shrink-0 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
        pressed ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
      }`}
    >
      {label}
    </button>
  );
}

/** Slider range around the maximum price that always holds the chosen price. */
function priceRange(maxPrice: number, price: number): { min: number; max: number } {
  const round = 50_000;
  const top = maxPrice > 0 ? maxPrice * 1.5 : 1_500_000;
  return {
    min: Math.floor(Math.min(maxPrice * 0.5, price) / round) * round,
    max: Math.ceil(Math.max(top, price) / round) * round,
  };
}

/** First day of the month that lies some months after a day. */
function monthAfter(isoDate: string, months: number): string {
  const [year, month] = isoDate.split("-").map(Number);
  return new Date(Date.UTC(year, month - 1 + months, 1)).toISOString().slice(0, 10);
}

function limitingLabel(t: (key: MessageKey) => string, factor: LimitingFactor): string {
  if (factor === "hard_equity") {
    return t("mortgage.limitingHardEquity");
  }
  if (factor === "equity") {
    return t("mortgage.limitingEquity");
  }
  return t("mortgage.limitingAffordability");
}

function formatWhole(locale: Locale, value: number): string {
  return formatAmount(locale, String(Math.round(value)), 0);
}

function formatMoneySafe(locale: Locale, value: number): string {
  return formatAmount(locale, Number.isFinite(value) ? value.toFixed(2) : "0.00", 2);
}
