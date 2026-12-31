import { useEffect, useMemo, useState, type ReactNode } from "react";

import { memberLabel, useI18n, type MessageKey } from "../i18n";
import { formatMonth } from "../i18n/format";
import { monthAfter, monthsBetween } from "../lib/months";
import {
  DEFAULT_PENSION_ASSUMPTIONS,
  PENSION_AGES,
  pensionIncome,
  type PensionAge,
  type PensionAssumptions,
} from "../lib/pension";
import { pillar3aBackPayment } from "../lib/pillar3a";
import { goalOutlook } from "../lib/savingGoal";
import {
  mergePensionAssumptions,
  pensionAssumptionsAreDefault,
  readPensionAssumptions,
  writePensionAssumptions,
} from "../pensionAssumptions";
import {
  freePerMonth,
  goalsForScope,
  pensionInputsForScope,
  pillar3aAccounts,
  plansForScope,
  type GoalFigures,
} from "../planningInputs";
import { todayLocalIso } from "../timezone";
import type { CashflowView, Dashboard, FamilyMember, PensionPlan, PlanningView, SavingGoal } from "../types";
import { Chart, dateAxis } from "./Chart";
import { NumberInput, roundInput } from "./NumberInput";
import { Choices, useFrancs } from "./PlanningParts";

const EXTRA_AMOUNTS = [0, 250, 500, 1000] as const;
/** Longest time the chart of a goal shows. */
const MAX_CHART_MONTHS = 240;
/** Pillar 3a can be drawn five years before the reference age. */
const FIRST_3A_AGE = 60;
const LAST_3A_AGE = 65;

export function GoalsBoard({
  dashboard,
  cashflow,
  planning,
  personFilter = null,
  onAddGoal,
  onEditGoal,
  onEditPension,
}: {
  dashboard: Dashboard;
  cashflow: CashflowView | null;
  planning: PlanningView;
  personFilter?: number | null;
  /** Missing for a viewer, like the two below. */
  onAddGoal?: () => void;
  onEditGoal?: (goal: SavingGoal) => void;
  onEditPension?: (plan: PensionPlan) => void;
}) {
  const { t } = useI18n();
  const today = todayLocalIso();
  const goals = useMemo(
    () => goalsForScope(dashboard, planning, personFilter, today),
    [dashboard, planning, personFilter, today],
  );
  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div>
        <h1 className="font-serif text-3xl tracking-tight text-ink">{t("planning.title")}</h1>
        <p className="mt-1 max-w-xl text-sm text-muted">{t("planning.subtitle")}</p>
      </div>
      <div className="grid gap-4 lg:grid-cols-2">
        <GoalsCard goals={goals} onAdd={onAddGoal} onEdit={onEditGoal} />
        <PensionCard
          dashboard={dashboard}
          cashflow={cashflow}
          planning={planning}
          goals={goals}
          personFilter={personFilter}
          year={Number(today.slice(0, 4))}
          onEdit={onEditPension}
        />
        <SaveMoreCard goals={goals} free={freePerMonth(cashflow, personFilter)} today={today} />
        <StepsCard
          dashboard={dashboard}
          planning={planning}
          personFilter={personFilter}
          year={Number(today.slice(0, 4))}
        />
      </div>
    </div>
  );
}

function Card({ title, action, children }: { title: string; action?: ReactNode; children: ReactNode }) {
  return (
    <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-6">
      <div className="flex items-start justify-between gap-3">
        <h2 className="font-serif text-xl tracking-tight">{title}</h2>
        {action}
      </div>
      {children}
    </section>
  );
}

function CardButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="inline-flex min-h-10 shrink-0 items-center rounded-full bg-pine-fill px-4 text-xs font-semibold text-white"
    >
      {label}
    </button>
  );
}

function GoalsCard({
  goals,
  onAdd,
  onEdit,
}: {
  goals: GoalFigures[];
  onAdd?: () => void;
  onEdit?: (goal: SavingGoal) => void;
}) {
  const { t } = useI18n();
  const francs = useFrancs();
  const perMonth = goals.reduce((sum, item) => sum + (item.monthsLeft === 0 ? 0 : item.monthly), 0);
  return (
    <Card
      title={t("planning.goalsTitle")}
      action={onAdd ? <CardButton label={t("planning.addGoal")} onClick={onAdd} /> : null}
    >
      {goals.length === 0 ? (
        <p className="mt-2 text-sm text-muted">{t("planning.noGoals")}</p>
      ) : (
        <p className="mt-1 text-sm text-muted">{t("planning.goalsMonthly", { amount: francs(perMonth) })}</p>
      )}
      <ul className="divide-y divide-line/70">
        {goals.map((item) => (
          <GoalRow key={item.goal.id} item={item} onEdit={onEdit} />
        ))}
      </ul>
    </Card>
  );
}

function GoalRow({ item, onEdit }: { item: GoalFigures; onEdit?: (goal: SavingGoal) => void }) {
  const { t, locale } = useI18n();
  const francs = useFrancs();
  const { goal } = item;
  const reached = item.monthsLeft === 0;
  const outcome = reached
    ? t("planning.goalReached")
    : item.monthsLeft === null
      ? t("planning.goalNoSaving")
      : t("planning.goalReachedIn", {
          amount: francs(item.monthly),
          month: formatMonth(locale, monthAfter(todayLocalIso(), item.monthsLeft)),
        });
  return (
    <li className="py-4">
      <div className="flex items-start justify-between gap-3">
        <h3 className="font-semibold">{goal.name}</h3>
        <GoalPill item={item} />
      </div>
      <div
        role="progressbar"
        aria-label={goal.name}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.floor(item.progress * 100)}
        className="mt-2 h-2.5 overflow-hidden rounded-full bg-sand"
      >
        <span
          className={`block h-full rounded-full ${item.late ? "bg-gold" : "bg-pine-fill"}`}
          style={{ width: `${item.progress * 100}%` }}
        />
      </div>
      <div className="mt-2 flex items-end justify-between gap-3 text-sm">
        <div>
          <p>{t("planning.goalProgress", { saved: francs(item.saved), target: francs(item.target) })}</p>
          <p className="text-muted">{outcome}</p>
        </div>
        {onEdit ? (
          <button
            type="button"
            aria-label={t("planning.editNamed", { name: goal.name })}
            onClick={() => onEdit(goal)}
            className="min-h-9 shrink-0 text-xs font-semibold text-pine underline"
          >
            {t("planning.edit")}
          </button>
        ) : null}
      </div>
      {item.late && item.neededMonthly !== null && goal.dueMonth !== null ? (
        <p className="mt-2 rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
          {t("planning.goalNeeded", {
            month: formatMonth(locale, `${goal.dueMonth}-01`),
            amount: francs(item.neededMonthly),
            more: francs(item.neededMonthly - item.monthly),
          })}
        </p>
      ) : null}
      {item.unknownBalance ? <p className="mt-2 text-xs text-gold">{t("planning.goalUnknownBalance")}</p> : null}
    </li>
  );
}

function GoalPill({ item }: { item: GoalFigures }) {
  const { t } = useI18n();
  if (item.monthsLeft !== 0 && item.goal.dueMonth === null) {
    return null;
  }
  const label = !item.late
    ? t(item.monthsLeft === 0 ? "planning.pillReached" : "planning.pillOnTrack")
    : item.monthsLate === null
      ? t("planning.pillOpen")
      : item.monthsLate === 1
        ? t("planning.pillLateOne")
        : t("planning.pillLate", { months: String(item.monthsLate) });
  return (
    <span
      className={`shrink-0 rounded-full px-3 py-1 text-xs font-semibold ${
        item.late ? "bg-gold-soft text-gold" : "bg-pine-soft text-pine"
      }`}
    >
      {label}
    </span>
  );
}

const INCOME_PARTS = [
  { key: "ahv", label: "planning.incomeAhv", color: "var(--color-pine-fill)" },
  { key: "fund", label: "planning.incomeFund", color: "var(--color-gold)" },
  { key: "wealth", label: "planning.incomeWealth", color: "var(--color-geb)" },
] as const satisfies ReadonlyArray<{ key: string; label: MessageKey; color: string }>;

/** What there is to live on each month after work, next to what is needed. */
function PensionCard({
  dashboard,
  cashflow,
  planning,
  goals,
  personFilter,
  year,
  onEdit,
}: {
  dashboard: Dashboard;
  cashflow: CashflowView | null;
  planning: PlanningView;
  goals: GoalFigures[];
  personFilter: number | null;
  year: number;
  onEdit?: (plan: PensionPlan) => void;
}) {
  const { t, locale } = useI18n();
  const francs = useFrancs();
  const [age, setAge] = useState<PensionAge>(65);
  const [assumptions, setAssumptions] = useState<PensionAssumptions>(() => readPensionAssumptions());
  useEffect(() => writePensionAssumptions(assumptions), [assumptions]);
  const inputs = useMemo(
    () => pensionInputsForScope(dashboard, cashflow, planning, goals, personFilter),
    [dashboard, cashflow, planning, goals, personFilter],
  );
  const income = pensionIncome(inputs.people, inputs.wealth, assumptions, age, year);
  const plans = plansForScope(planning, personFilter);
  const named = (list: PensionPlan[]) =>
    list.map((plan) => personName(dashboard.familyMembers, plan.memberId, locale)).join(", ");
  const withoutYear = plans.filter((plan) => plan.birthYear === null);
  const need = inputs.spending === null ? null : inputs.spending * assumptions.needShare;
  const scale = income === null ? 0 : Math.max(income.total, need ?? 0);
  return (
    <Card title={t("planning.pensionTitle")}>
      <p className="mt-1 text-sm text-muted">{t("planning.pensionBasis")}</p>
      <div className="mt-3">
        <Choices
          label={t("planning.pensionAge")}
          options={PENSION_AGES.map((value) => ({ value, label: t("planning.atAge", { age: String(value) }) }))}
          value={age}
          onChange={setAge}
        />
      </div>
      {income === null ? (
        <p className="mt-4 text-sm text-muted">{t("planning.pensionMissing")}</p>
      ) : (
        <>
          <p className="mt-4 font-serif text-4xl tracking-tight">{francs(income.total)}</p>
          <p className="text-sm text-muted">{t("planning.perMonth")}</p>
          {need !== null ? (
            <p className={`mt-2 text-sm font-semibold ${income.total >= need ? "text-pine" : "text-clay"}`}>
              {t(income.total >= need ? "planning.pensionEnough" : "planning.pensionShort", {
                amount: francs(Math.abs(income.total - need)),
              })}
            </p>
          ) : null}
          <div className="relative mt-4">
            <div className="flex h-4 overflow-hidden rounded-full bg-sand">
              {INCOME_PARTS.map((part) => (
                <span
                  key={part.key}
                  className="h-full"
                  style={{ width: `${scale > 0 ? (income[part.key] / scale) * 100 : 0}%`, background: part.color }}
                />
              ))}
            </div>
            {need !== null && scale > 0 ? (
              <span
                aria-hidden="true"
                className="absolute -top-1 h-6 w-0.5 -translate-x-full bg-ink"
                style={{ left: `${(need / scale) * 100}%` }}
              />
            ) : null}
          </div>
          <p className="mt-2 text-xs text-muted">
            {need === null ? t("planning.needMissing") : t("planning.needLine", { amount: francs(need) })}
          </p>
          <dl className="mt-3 divide-y divide-line/70 text-sm">
            {INCOME_PARTS.map((part) => (
              <div key={part.key} className="flex items-center justify-between gap-3 py-2">
                <dt className="flex items-center gap-2">
                  <span className="h-2.5 w-2.5 rounded-full" style={{ background: part.color }} />
                  {t(part.label)}
                </dt>
                <dd className="whitespace-nowrap font-medium">{francs(income[part.key])}</dd>
              </div>
            ))}
          </dl>
          <p className="mt-2 text-xs text-muted">
            {t("planning.capitalAt", { amount: francs(income.capital), age: String(age), years: String(income.years) })}
          </p>
          {inputs.withoutPension.length > 0 ? (
            <p className="mt-2 text-xs text-gold">
              {t("planning.pensionPartly", { names: named(inputs.withoutPension) })}
            </p>
          ) : null}
          {withoutYear.length > 0 ? (
            <p className="mt-2 text-xs text-gold">{t("planning.pensionWithout", { names: named(withoutYear) })}</p>
          ) : null}
          {inputs.incomplete ? <p className="mt-2 text-xs text-gold">{t("planning.incomplete")}</p> : null}
        </>
      )}
      {onEdit ? (
        <div className="mt-4 flex flex-wrap gap-2">
          {plans.map((plan) => (
            <button
              key={plan.memberId}
              type="button"
              onClick={() => onEdit(plan)}
              className="min-h-10 rounded-full border border-line px-4 text-xs font-semibold"
            >
              {t("planning.editPension", { name: personName(dashboard.familyMembers, plan.memberId, locale) })}
            </button>
          ))}
        </div>
      ) : null}
      <PensionAssumptionsPanel assumptions={assumptions} couple={inputs.people.length === 2} onChange={setAssumptions} />
    </Card>
  );
}

function PensionAssumptionsPanel({
  assumptions,
  couple,
  onChange,
}: {
  assumptions: PensionAssumptions;
  couple: boolean;
  onChange: (next: PensionAssumptions) => void;
}) {
  const { t } = useI18n();
  const rows = [
    { key: "needShare", label: "planning.needShare" },
    { key: "returnRate", label: "planning.returnRate" },
    { key: "inflation", label: "planning.inflation" },
    { key: "fundChangePerYear", label: "planning.fundChange" },
  ] as const;
  const update = (patch: Partial<PensionAssumptions>) => onChange(mergePensionAssumptions({ ...assumptions, ...patch }));
  return (
    <details className="mt-4 border-t border-line/70 pt-3 text-sm">
      <summary className="cursor-pointer font-semibold">{t("planning.assumptions")}</summary>
      <div className="mt-3 grid gap-3">
        {rows.map((row) => (
          <label key={row.key} className="flex items-center justify-between gap-3">
            <span>{t(row.label)}</span>
            <span className="flex items-center gap-2 text-muted">
              <NumberInput
                className="w-20 text-right"
                value={roundInput(assumptions[row.key] * 100)}
                onChange={(value) => update({ [row.key]: value / 100 })}
              />
              {t("planning.percent")}
            </span>
          </label>
        ))}
        {couple ? (
          <label className="flex items-center justify-between gap-3">
            <span>{t("planning.married")}</span>
            <input
              type="checkbox"
              checked={assumptions.married}
              onChange={(event) => update({ married: event.target.checked })}
              className="h-5 w-5 accent-pine-fill"
            />
          </label>
        ) : null}
        {pensionAssumptionsAreDefault(assumptions) ? null : (
          <button
            type="button"
            onClick={() => onChange({ ...DEFAULT_PENSION_ASSUMPTIONS })}
            className="justify-self-end text-xs font-semibold text-pine underline"
          >
            {t("planning.reset")}
          </button>
        )}
        <p className="text-xs text-muted">{t("planning.assumptionsNote")}</p>
      </div>
    </details>
  );
}

/** How much sooner a goal is reached with more money per month. */
function SaveMoreCard({ goals, free, today }: { goals: GoalFigures[]; free: number | null; today: string }) {
  const { t, locale } = useI18n();
  const francs = useFrancs();
  const [extra, setExtra] = useState<number>(EXTRA_AMOUNTS[1]);
  const [chosen, setChosen] = useState<number | null>(null);
  const open = goals.filter((item) => item.monthsLeft !== 0);
  const item = open.find((candidate) => candidate.goal.id === chosen) ?? open.find((candidate) => candidate.late) ?? open[0];
  if (!item) {
    return (
      <Card title={t("planning.moreTitle")}>
        <p className="mt-2 text-sm text-muted">{t("planning.moreNoGoal")}</p>
      </Card>
    );
  }
  const faster = goalOutlook({ ...item, monthly: item.monthly + extra, dueMonth: item.goal.dueMonth }, today);
  return (
    <Card title={t("planning.moreTitle")}>
      <label className="mt-2 flex flex-wrap items-center gap-2 text-sm text-muted">
        {t("planning.moreHint")}
        <select
          value={item.goal.id}
          onChange={(event) => setChosen(Number(event.target.value))}
          className="min-h-10 rounded-xl border border-line bg-card px-2 text-ink"
        >
          {open.map((candidate) => (
            <option key={candidate.goal.id} value={candidate.goal.id}>
              {candidate.goal.name}
            </option>
          ))}
        </select>
      </label>
      <div className="mt-3">
        <Choices
          label={t("planning.moreAmount")}
          options={EXTRA_AMOUNTS.map((value) => ({ value, label: `+ ${francs(value).split(" ")[1]}` }))}
          value={extra}
          onChange={setExtra}
        />
      </div>
      <dl className="mt-4 grid gap-2 text-sm">
        <Row
          label={t("planning.moreReached")}
          value={
            faster.monthsLeft === null
              ? t("planning.moreNever")
              : formatMonth(locale, monthAfter(today, faster.monthsLeft))
          }
        />
        {free !== null ? <Row label={t("planning.moreFree")} value={francs(free - extra)} warn={free < extra} /> : null}
        <Row label={t("planning.moreFiveYears")} value={francs((item.monthly + extra) * 60)} />
      </dl>
      <GoalChart item={item} extra={extra} today={today} />
    </Card>
  );
}

function Row({ label, value, warn = false }: { label: string; value: string; warn?: boolean }) {
  return (
    <div className="flex items-baseline justify-between gap-3">
      <dt className="text-muted">{label}</dt>
      <dd className={`text-right font-semibold ${warn ? "text-clay" : ""}`}>{value}</dd>
    </div>
  );
}

function GoalChart({ item, extra, today }: { item: GoalFigures; extra: number; today: string }) {
  const { t, locale } = useI18n();
  const francs = useFrancs();
  const { saved, target, monthly, monthsLeft, goal } = item;
  const { dates, axis, faster, planned, lines } = useMemo(() => {
    const due = goal.dueMonth === null ? 0 : monthsBetween(today, goal.dueMonth);
    const months = Math.min(MAX_CHART_MONTHS, Math.max(12, due, monthsLeft ?? 60));
    const dates = Array.from({ length: months + 1 }, (_, month) => monthAfter(today, month));
    const path = (perMonth: number) => dates.map((_, month) => Math.min(target, saved + perMonth * month));
    const planned = path(monthly);
    return {
      dates,
      axis: dateAxis(locale, dates),
      faster: path(monthly + extra),
      planned,
      lines: [{ key: "planned", values: planned, color: "var(--color-ink)", dashed: true }],
    };
  }, [saved, target, monthly, monthsLeft, goal.dueMonth, extra, today, locale]);
  return (
    <Chart
      compact
      label={t("planning.moreChart", { name: goal.name })}
      values={faster}
      lines={lines}
      positions={axis.positions}
      ticks={axis.ticks}
      reading={(index) => ({
        title: formatMonth(locale, dates[index]),
        rows: [
          { label: t("planning.chartMore"), value: francs(faster[index]) },
          { label: t("planning.chartPlanned"), value: francs(planned[index]) },
        ],
      })}
      legend={[
        { label: t("planning.chartMore"), color: "var(--color-pine)", kind: "line" },
        { label: t("planning.chartPlanned"), color: "var(--color-ink)", kind: "dashed" },
      ]}
    />
  );
}

/** What can be done today, from the entered details. */
function StepsCard({
  dashboard,
  planning,
  personFilter,
  year,
}: {
  dashboard: Dashboard;
  planning: PlanningView;
  personFilter: number | null;
  year: number;
}) {
  const { t, locale } = useI18n();
  const francs = useFrancs();
  const steps: Array<{ key: string; title: string; value: string; text: string }> = [];
  for (const plan of plansForScope(planning, personFilter)) {
    const name = personName(dashboard.familyMembers, plan.memberId, locale);
    const back = pillar3aBackPayment(
      plan.pillar3aPayments.map((payment) => ({ year: payment.year, amount: Number(payment.amountChf) })),
      year,
    );
    if (back.gaps.length > 0) {
      const gaps = back.gaps
        .map((gap) => t("planning.step3aGap", { year: String(gap.year), amount: francs(gap.amount), until: String(gap.until) }))
        .join(" ");
      steps.push({
        key: `3a-${plan.memberId}`,
        title: t("planning.step3a", { name }),
        value: francs(back.possible),
        text: `${gaps} ${t(back.yearPaid ? "planning.step3aReady" : "planning.step3aFirst", { year: String(year) })}`,
      });
    }
    if (Number(plan.buyInChf ?? 0) > 0) {
      steps.push({
        key: `fund-${plan.memberId}`,
        title: t("planning.stepFund", { name }),
        value: francs(Number(plan.buyInChf)),
        text: t("planning.stepFundHint"),
      });
    }
  }
  const accounts = pillar3aAccounts(dashboard, personFilter);
  if (accounts > 0) {
    const years = Math.min(accounts, LAST_3A_AGE - FIRST_3A_AGE + 1);
    steps.push({
      key: "draw",
      title: t("planning.stepDraw"),
      value: t(accounts === 1 ? "planning.oneAccount" : "planning.accounts", { count: String(accounts) }),
      text:
        accounts === 1
          ? t("planning.stepDrawOne")
          : t("planning.stepDrawHint", { years: String(years), age: String(LAST_3A_AGE - years + 1) }),
    });
  }
  return (
    <Card title={t("planning.stepsTitle")}>
      {steps.length === 0 ? <p className="mt-2 text-sm text-muted">{t("planning.noSteps")}</p> : null}
      <ul className="mt-1 divide-y divide-line/70">
        {steps.map((step) => (
          <li key={step.key} className="py-3">
            <div className="flex items-baseline justify-between gap-3">
              <h3 className="font-semibold">{step.title}</h3>
              <p className="whitespace-nowrap font-semibold text-pine">{step.value}</p>
            </div>
            <p className="mt-1 text-sm text-muted">{step.text}</p>
          </li>
        ))}
      </ul>
      <p className="mt-2 text-xs text-muted">{t("planning.stepsNote")}</p>
    </Card>
  );
}

function personName(members: FamilyMember[], id: number, locale: Parameters<typeof memberLabel>[0]): string {
  return memberLabel(locale, members.find((member) => member.id === id)?.name ?? "");
}
