import { useEffect, useMemo, useState } from "react";

import { useI18n, type Locale, type MessageKey } from "../i18n";
import { formatAmount } from "../i18n/format";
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
import { mortgageInputsForScope } from "../mortgageInputs";
import type { CashflowView, Dashboard } from "../types";

const EQUITY_COLOR = "var(--color-pine-fill)";
const MORTGAGE_COLOR = "var(--color-muted)";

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
        <section className="rounded-[22px] border border-line bg-card p-4 sm:p-6">
          <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">{t("mortgage.todayTitle")}</p>
          <p className="mt-3 text-sm text-muted">{t("mortgage.maxPriceToday")}</p>
          <p className="mt-2 font-serif text-4xl tracking-tight sm:text-5xl">
            {t("mortgage.currency")} {formatWhole(locale, maxPrice)}
          </p>
          <p className="mt-2 text-sm text-muted">
            {t("mortgage.limitedBy", { factor: limitingLabel(t, result.maxLtv.limitingFactor) })}
          </p>
        </section>

        <DesiredPriceCard
          price={checkedPrice}
          scenario={desired}
          onPrice={updateDesiredPrice}
        />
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

function DesiredPriceCard({
  price,
  scenario,
  onPrice,
}: {
  price: number;
  scenario: MortgageScenario;
  /** `null` follows the maximum purchase price again. */
  onPrice: (value: number | null) => void;
}) {
  const { t, locale } = useI18n();
  const affordabilityPct = scenario.affordabilityRatio * 100;
  const [draft, setDraft] = useState(formatWhole(locale, price));
  const [editing, setEditing] = useState(false);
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
  inputs: ReturnType<typeof mortgageInputsForScope>;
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
      <div className="mt-4 flex h-4 overflow-hidden rounded-full bg-sand">
        {equityPct > 0 ? <span className="h-full" style={{ width: `${equityPct}%`, background: EQUITY_COLOR }} /> : null}
        {mortgagePct > 0 ? (
          <span className="h-full" style={{ width: `${Math.max(0, 100 - equityPct)}%`, background: MORTGAGE_COLOR }} />
        ) : null}
      </div>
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
  inputs: ReturnType<typeof mortgageInputsForScope>;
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
      <div className="flex items-center justify-between gap-2">
        <p className="text-sm text-muted">{t("mortgage.fromWealth")}</p>
        {modified ? (
          <button type="button" onClick={onReset} className="text-xs font-semibold text-pine underline">
            {t("mortgage.reset")}
          </button>
        ) : null}
      </div>
      <dl className="grid gap-3 text-sm">
        <FundRow label={t("mortgage.freeWealth")} value={inputs.freeWealth} />
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Toggle
              pressed={assumptions.includePillar3a}
              label={t("mortgage.pillar3a")}
              onToggle={() => onChange({ includePillar3a: !assumptions.includePillar3a })}
            />
            <dt>{t("mortgage.pillar3a")}</dt>
          </div>
          <dd>
            {t("mortgage.currency")} {formatMoneySafe(locale, inputs.pillar3a)}
          </dd>
        </div>
        <div className="grid gap-2">
          <div className="flex items-center justify-between gap-3">
            <div className="flex items-center gap-2">
              <Toggle
                pressed={assumptions.includePillar2}
                label={t("mortgage.pillar2")}
                onToggle={() => onChange({ includePillar2: !assumptions.includePillar2 })}
              />
              <dt>{t("mortgage.pillar2")}</dt>
            </div>
            <dd>
              {t("mortgage.currency")} {formatMoneySafe(locale, inputs.pillar2)}
            </dd>
          </div>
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
        </div>
        <FundRow label={t("mortgage.income")} value={inputs.grossAnnualIncome} />
      </dl>
      <div className="grid grid-cols-2 gap-2">
        <NumberField
          label={t("mortgage.sideCosts")}
          value={assumptions.sideCostRate * 100}
          onChange={(value) => onChange({ sideCostRate: value / 100 })}
        />
        <NumberField
          label={t("mortgage.liquidityReserve")}
          value={assumptions.liquidityReserve}
          onChange={(value) => onChange({ liquidityReserve: value })}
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
      <p className="text-xs text-muted">{t("mortgage.taxHint")}</p>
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
  inputs: ReturnType<typeof mortgageInputsForScope>,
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

function FundRow({ label, value }: { label: string; value: number }) {
  const { t, locale } = useI18n();
  return (
    <div className="flex items-center justify-between gap-3">
      <dt>{label}</dt>
      <dd>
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
      className={`relative h-6 w-10 rounded-full transition ${pressed ? "bg-pine-fill" : "bg-sand"}`}
    >
      <span
        className={`absolute top-0.5 h-5 w-5 rounded-full bg-card shadow-sm transition ${
          pressed ? "left-4" : "left-0.5"
        }`}
      />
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
  const [draft, setDraft] = useState(String(roundInput(value)));
  useEffect(() => {
    setDraft(String(roundInput(value)));
  }, [value]);
  return (
    <label className="grid gap-1 text-xs text-muted">
      {label}
      <input
        type="number"
        inputMode="decimal"
        step="any"
        value={draft}
        onChange={(event) => {
          const next = event.target.value;
          setDraft(next);
          const parsed = Number(next);
          if (Number.isFinite(parsed)) {
            onChange(parsed);
          }
        }}
        className="min-h-10 rounded-xl border border-line bg-card px-2 py-1 text-sm text-ink"
      />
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

function roundInput(value: number): number {
  return Math.round(value * 1000) / 1000;
}
