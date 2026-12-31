import { useMemo, useState } from "react";

import {
  categoryColor,
  categoryLabel,
  isCustomCategory,
} from "../cashflowCategories";
import { filterCashflowForPerson } from "../cashflowFilter";
import { periodTotals } from "../cashflowMath";
import { addDecimal } from "../decimal";
import { memberLabel, useI18n, type Locale, type MessageKey } from "../i18n";
import { formatMoney, formatPercent } from "../i18n/format";
import { sanitizePersonFilter } from "../personFilter";
import type {
  CashflowCategory,
  CashflowView,
  CategoryBreakdown,
  FamilyMember,
  MemberIncomeView,
  PeriodTotals,
  PersonCashflow,
  PersonPeriodTotals,
  RecurringExpenseView,
  RecurringSavingView,
  RecurringTaxView,
} from "../types";
import { Money } from "./Money";

type Period = "month" | "year";
type FrequencyFilter = "all" | "monthly" | "quarterly" | "yearly";
type EntryTab = "expenses" | "taxes" | "savings" | "incomes";

const FREQUENCY_KEYS: Record<string, MessageKey> = {
  monthly: "cashflow.monthly",
  quarterly: "cashflow.quarterly",
  yearly: "cashflow.yearly",
};

export function CashflowBoard({
  cashflow,
  personFilter = null,
  onEditIncome,
  onEditExpense,
  onEditSaving,
  onEditTax,
  onDeleteExpense,
  onDeleteSaving,
  onDeleteTax,
  onAddExpense,
  onAddIncome,
  onAddSaving,
  onAddTax,
  onManageCategories,
}: {
  cashflow: CashflowView;
  personFilter?: number | null;
  onEditIncome?: (memberId: number) => void;
  onEditExpense?: (expense: RecurringExpenseView) => void;
  onEditSaving?: (saving: RecurringSavingView) => void;
  onEditTax?: (tax: RecurringTaxView) => void;
  onDeleteExpense?: (id: number) => void;
  onDeleteSaving?: (id: number) => void;
  onDeleteTax?: (id: number) => void;
  onAddExpense?: () => void;
  onAddIncome?: () => void;
  onAddSaving?: () => void;
  onAddTax?: () => void;
  onManageCategories?: (kind: "expense" | "saving" | "tax") => void;
}) {
  const { t, locale } = useI18n();
  const [period, setPeriod] = useState<Period>("month");
  const [tab, setTab] = useState<EntryTab>("expenses");
  const [query, setQuery] = useState("");
  const [frequency, setFrequency] = useState<FrequencyFilter>("all");
  const [expenseCategory, setExpenseCategory] = useState<string | null>(null);
  const [savingCategory, setSavingCategory] = useState<string | null>(null);
  const [taxCategory, setTaxCategory] = useState<string | null>(null);
  const activePersonFilter = sanitizePersonFilter(personFilter, cashflow.members);
  const scoped = useMemo(
    () => filterCashflowForPerson(cashflow, activePersonFilter),
    [cashflow, activePersonFilter],
  );
  const showPeople = activePersonFilter === null;
  const membersById = useMemo(() => {
    const map = new Map<number, FamilyMember>();
    for (const member of scoped.members) {
      map.set(member.id, member);
    }
    return map;
  }, [scoped.members]);
  const { savings, taxes, expenseCategories, savingCategories, taxCategories } = scoped;
  const isYear = period === "year";
  const totals = shownTotals(scoped, isYear);
  const periodWord = isYear ? t("cashflow.periodYear") : t("cashflow.periodMonth");
  const allowance = scaleValue(scoped.allowanceMonthly, period);
  const yearEndNote = yearEndHint(isYear, totals, t, locale);

  const visibleExpenses = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return scoped.expenses.filter((expense) => {
      if (frequency !== "all" && expense.frequency !== frequency) {
        return false;
      }
      if (expenseCategory && expense.category !== expenseCategory) {
        return false;
      }
      if (!needle) {
        return true;
      }
      const owner = expense.ownerId == null ? "" : (membersById.get(expense.ownerId)?.name ?? "");
      return `${expense.name} ${expense.category} ${categoryLabel(t, expense.category, expenseCategories)} ${owner} ${expense.notes ?? ""}`
        .toLowerCase()
        .includes(needle);
    });
  }, [scoped.expenses, query, frequency, expenseCategory, membersById, expenseCategories, t]);

  const visibleTaxes = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return taxes.filter((tax) => {
      if (frequency !== "all" && tax.frequency !== frequency) {
        return false;
      }
      if (taxCategory && tax.category !== taxCategory) {
        return false;
      }
      if (!needle) {
        return true;
      }
      const owner = tax.ownerId == null ? "" : (membersById.get(tax.ownerId)?.name ?? "");
      return `${tax.name} ${tax.category} ${categoryLabel(t, tax.category, taxCategories)} ${owner} ${tax.notes ?? ""}`
        .toLowerCase()
        .includes(needle);
    });
  }, [taxes, query, frequency, taxCategory, membersById, taxCategories, t]);

  const visibleSavings = useMemo(() => {
    const needle = query.trim().toLowerCase();
    return savings.filter((saving) => {
      if (frequency !== "all" && saving.frequency !== frequency) {
        return false;
      }
      if (savingCategory && saving.category !== savingCategory) {
        return false;
      }
      if (!needle) {
        return true;
      }
      const owner = saving.ownerId == null ? "" : (membersById.get(saving.ownerId)?.name ?? "");
      return `${saving.name} ${saving.category} ${categoryLabel(t, saving.category, savingCategories)} ${owner} ${saving.notes ?? ""}`
        .toLowerCase()
        .includes(needle);
    });
  }, [savings, query, frequency, savingCategory, membersById, savingCategories, t]);

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div className="flex flex-col gap-3 lg:flex-row lg:items-end lg:justify-between">
        <h1 className="font-serif text-3xl tracking-tight">{t("cashflow.pageTitle")}</h1>
        <div className="flex flex-wrap items-center gap-2">
          <div role="group" aria-label={t("cashflow.periodMonth")} className="flex rounded-full bg-sand p-1">
            <ModeButton active={period === "month"} label={t("cashflow.periodMonth")} onClick={() => setPeriod("month")} />
            <ModeButton active={period === "year"} label={t("cashflow.periodYear")} onClick={() => setPeriod("year")} />
          </div>
          {onAddIncome ? (
            <button type="button" onClick={onAddIncome} className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold">
              {t("cashflow.addIncome")}
            </button>
          ) : null}
          {onAddExpense ? (
            <button type="button" onClick={onAddExpense} className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold">
              {t("cashflow.addExpense")}
            </button>
          ) : null}
          {onAddTax ? (
            <button
              type="button"
              onClick={onAddTax}
              className="min-h-11 rounded-xl border border-tax bg-card px-3 py-2 text-sm font-semibold text-tax"
            >
              {t("cashflow.addTax")}
            </button>
          ) : null}
          {onAddSaving ? (
            <button type="button" onClick={onAddSaving} className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90">
              {t("cashflow.addSaving")}
            </button>
          ) : null}
        </div>
      </div>
      {scoped.missingFx ? <p className="text-sm text-gold">{t("cashflow.missingFx")}</p> : null}
      <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-4">
        <KpiCard
          label={t("cashflow.incomeCard")}
          value={totals.income}
          hint={
            isPositive(allowance)
              ? t(isYear ? "cashflow.incomeSublineYear" : "cashflow.incomeSubline", {
                  period: periodWord.toLowerCase(),
                  amount: formatMoney(locale, allowance),
                })
              : t("cashflow.incomeSublinePlain", { period: periodWord.toLowerCase() })
          }
          note={
            totals.incomeAfterTax
              ? [yearEndNote, t("cashflow.incomeAfterTax", { amount: formatMoney(locale, totals.incomeAfterTax) })]
                  .filter(Boolean)
                  .join(" · ")
              : yearEndNote
          }
        />
        <KpiCard
          label={t("cashflow.taxCard")}
          value={totals.taxes}
          hint={
            totals.taxesSharePct
              ? t("cashflow.shareOfIncome", { value: formatPercent(locale, totals.taxesSharePct) })
              : t("common.notAvailable")
          }
          tax
        />
        <KpiCard
          label={t("cashflow.expenseCard")}
          value={totals.expenses}
          hint={shareHint(locale, t, totals.expenseSharePct, totals.expenseAfterTaxPct)}
        />
        <KpiCard
          label={t("cashflow.savingsCard")}
          value={totals.savings}
          hint={shareHint(locale, t, totals.savingsSharePct, totals.savingsAfterTaxPct)}
        />
      </div>

      <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-5">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <h2 className="font-serif text-xl tracking-tight">{t("cashflow.distributionTitle")}</h2>
          <span className="rounded-full bg-gold-soft px-3 py-1 text-sm font-semibold text-gold">
            {t("cashflow.freeAvailablePill", {
              amount: formatMoney(locale, totals.free ?? "0"),
              pct: totals.freeSharePct ? formatPercent(locale, totals.freeSharePct) : t("common.notAvailable"),
            })}
          </span>
        </div>
        <DistributionBar
          taxPct={totals.taxesSharePct ?? "0"}
          expensePct={totals.expenseSharePct ?? "0"}
          savingPct={totals.savingsSharePct ?? "0"}
          freePct={totals.freeSharePct ?? "0"}
        />
      </section>

      <div className="grid min-w-0 gap-4 lg:grid-cols-2">
        <CategoryPanel
          title={t("cashflow.categoriesTitle")}
          empty={t("cashflow.categoriesEmpty")}
          rows={scoped.expenseCategoryBreakdown}
          categories={expenseCategories}
          period={period}
          active={expenseCategory}
          onSelect={(slug) => {
            setExpenseCategory(slug);
            setTab("expenses");
          }}
          onManage={onManageCategories ? () => onManageCategories("expense") : undefined}
        />
        <CategoryPanel
          title={t("cashflow.savingsTitle")}
          empty={t("cashflow.savingsEmpty")}
          rows={scoped.savingCategoryBreakdown}
          categories={savingCategories}
          period={period}
          active={savingCategory}
          onSelect={(slug) => {
            setSavingCategory(slug);
            setTab("savings");
          }}
          onManage={onManageCategories ? () => onManageCategories("saving") : undefined}
        />
      </div>

      <CategoryPanel
        title={t("cashflow.taxesTitle")}
        empty={t("cashflow.taxesEmpty")}
        rows={scoped.taxCategoryBreakdown}
        categories={taxCategories}
        period={period}
        active={taxCategory}
        onSelect={(slug) => {
          setTaxCategory(slug);
          setTab("taxes");
        }}
        onManage={onManageCategories ? () => onManageCategories("tax") : undefined}
      />

      {showPeople ? (
        <PeopleTable
          people={scoped.people}
          figures={isYear ? scoped.peopleAnnual : scoped.peopleMonthly}
          totals={totals}
          period={period}
        />
      ) : null}

      <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-5">
        <div className="flex flex-wrap items-end justify-between gap-3">
          <h2 className="font-serif text-xl tracking-tight">{t("cashflow.entriesTitle")}</h2>
          <div className="flex flex-wrap gap-2">
            <TabButton active={tab === "expenses"} label={t("cashflow.expensesTab", { count: String(scoped.expenses.length) })} onClick={() => setTab("expenses")} />
            <TabButton active={tab === "taxes"} label={t("cashflow.taxesTab", { count: String(taxes.length) })} onClick={() => setTab("taxes")} />
            <TabButton active={tab === "savings"} label={t("cashflow.savingsTab", { count: String(savings.length) })} onClick={() => setTab("savings")} />
            <TabButton active={tab === "incomes"} label={t("cashflow.incomesTab")} onClick={() => setTab("incomes")} />
          </div>
        </div>
        {tab !== "incomes" ? (
          <div className="mt-4 flex flex-wrap items-center gap-2">
            <input
              id="expense-filter"
              value={query}
              placeholder={t("cashflow.searchPlaceholder")}
              onChange={(event) => setQuery(event.target.value)}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm"
            />
            <select
              id="expense-frequency"
              value={frequency}
              onChange={(event) => setFrequency(event.target.value as FrequencyFilter)}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm"
            >
              <option value="all">{t("cashflow.filterAll")}</option>
              <option value="monthly">{t("cashflow.monthly")}</option>
              <option value="quarterly">{t("cashflow.quarterly")}</option>
              <option value="yearly">{t("cashflow.yearly")}</option>
            </select>
            {tab === "expenses" && expenseCategory ? (
              <button
                type="button"
                onClick={() => setExpenseCategory(null)}
                className="min-h-11 rounded-full bg-sand px-3 py-2 text-sm"
              >
                {t("cashflow.categoryChip", { category: categoryLabel(t, expenseCategory, expenseCategories) })} ✕
              </button>
            ) : null}
            {tab === "savings" && savingCategory ? (
              <button
                type="button"
                onClick={() => setSavingCategory(null)}
                className="min-h-11 rounded-full bg-sand px-3 py-2 text-sm"
              >
                {t("cashflow.categoryChip", { category: categoryLabel(t, savingCategory, savingCategories) })} ✕
              </button>
            ) : null}
            {tab === "taxes" && taxCategory ? (
              <button
                type="button"
                onClick={() => setTaxCategory(null)}
                className="min-h-11 rounded-full bg-sand px-3 py-2 text-sm"
              >
                {t("cashflow.categoryChip", { category: categoryLabel(t, taxCategory, taxCategories) })} ✕
              </button>
            ) : null}
          </div>
        ) : null}
        {tab === "expenses" ? (
          <EntryTable
            rows={visibleExpenses}
            categories={expenseCategories}
            membersById={membersById}
            period={period}
            empty={t("cashflow.empty")}
            onEdit={onEditExpense}
            onDelete={onDeleteExpense}
          />
        ) : null}
        {tab === "taxes" ? (
          <EntryTable
            rows={visibleTaxes}
            categories={taxCategories}
            membersById={membersById}
            period={period}
            empty={t("cashflow.taxesEmpty")}
            onEdit={onEditTax && ((row) => onEditTax(row as RecurringTaxView))}
            onDelete={onDeleteTax}
          />
        ) : null}
        {tab === "savings" ? (
          <EntryTable
            rows={visibleSavings}
            categories={savingCategories}
            membersById={membersById}
            period={period}
            empty={t("cashflow.savingsEmpty")}
            onEdit={onEditSaving && ((row) => onEditSaving(row as RecurringSavingView))}
            onDelete={onDeleteSaving}
          />
        ) : null}
        {tab === "incomes" ? (
          <IncomeTable
            people={scoped.people}
            incomes={scoped.incomes}
            period={period}
            onEdit={onEditIncome}
          />
        ) : null}
      </section>
    </div>
  );
}

function KpiCard({
  label,
  value,
  hint,
  note,
  tax = false,
}: {
  label: string;
  value: string | null;
  hint: string;
  note?: string | null;
  tax?: boolean;
}) {
  return (
    <article className={`rounded-[22px] border bg-card p-4 ${tax ? "border-tax/50" : "border-line"}`}>
      <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">{label}</p>
      <p className={`mt-2 font-serif text-3xl tracking-tight ${tax ? "text-tax" : ""}`}>
        <Money value={value} whole withCurrency />
      </p>
      <p className="mt-1 text-sm text-muted">{hint}</p>
      {note ? <p className="mt-1 text-xs text-muted">{note}</p> : null}
    </article>
  );
}

function DistributionBar({
  taxPct,
  expensePct,
  savingPct,
  freePct,
}: {
  taxPct: string;
  expensePct: string;
  savingPct: string;
  freePct: string;
}) {
  const { t, locale } = useI18n();
  const tax = Math.max(0, Number(taxPct));
  const expense = Math.max(0, Number(expensePct));
  const saving = Math.max(0, Number(savingPct));
  const free = Math.max(0, Number(freePct));
  return (
    <div className="mt-4">
      <div className="flex h-4 overflow-hidden rounded-full bg-sand">
        <span className="bg-tax" style={{ width: `${tax}%` }} />
        <span className="bg-clay/80" style={{ width: `${expense}%` }} />
        <span className="bg-pine-fill" style={{ width: `${saving}%` }} />
        <span className="bg-gold/80" style={{ width: `${free}%` }} />
      </div>
      <ul className="mt-3 flex flex-wrap gap-4 text-sm">
        <li>{t("cashflow.taxCard")} {formatPercent(locale, taxPct)}</li>
        <li>{t("cashflow.expenseCard")} {formatPercent(locale, expensePct)}</li>
        <li>{t("cashflow.savingsCard")} {formatPercent(locale, savingPct)}</li>
        <li>{t("cashflow.freeCard")} {formatPercent(locale, freePct)}</li>
      </ul>
    </div>
  );
}

function CategoryPanel({
  title,
  empty,
  rows,
  categories,
  period,
  active,
  onSelect,
  onManage,
}: {
  title: string;
  empty: string;
  rows: CategoryBreakdown[];
  categories: CashflowCategory[];
  period: Period;
  active: string | null;
  onSelect: (slug: string) => void;
  onManage?: () => void;
}) {
  const { t, locale } = useI18n();
  return (
    <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <div className="flex items-center justify-between gap-3">
        <h2 className="font-serif text-xl tracking-tight">{title}</h2>
        {onManage ? (
          <button type="button" onClick={onManage} className="text-sm font-semibold text-pine">
            {t("cashflow.manageCategories")}
          </button>
        ) : null}
      </div>
      {rows.length === 0 ? (
        <p className="mt-4 text-sm text-muted">{empty}</p>
      ) : (
        <ul className="mt-4 space-y-3">
          {rows.map((row) => {
            const width = row.sharePct === null ? 0 : Math.max(0, Number(row.sharePct));
            return (
              <li key={row.category}>
                <button
                  type="button"
                  onClick={() => onSelect(row.category)}
                  className={`flex w-full items-baseline justify-between gap-3 text-left text-sm ${
                    active === row.category ? "text-pine" : ""
                  }`}
                >
                  <span className="flex items-center gap-2">
                    <span
                      className="inline-block h-2.5 w-2.5 rounded-full"
                      style={{ backgroundColor: categoryColor(row.category, categories) }}
                    />
                    {categoryLabel(t, row.category, categories)}
                    {isCustomCategory(row.category, categories) ? (
                      <span className="rounded-full bg-sand px-2 py-0.5 text-[11px] text-muted">
                        {t("cashflow.customBadge")}
                      </span>
                    ) : null}
                  </span>
                  <span className="flex items-baseline gap-2">
                    <span className="text-xs text-muted">
                      {row.sharePct === null ? "" : formatPercent(locale, row.sharePct)}
                    </span>
                    <Money value={scaleValue(row.monthlyBase, period)} whole withCurrency />
                  </span>
                </button>
                <div className="mt-1 h-2 overflow-hidden rounded-full bg-sand">
                  <span
                    className="block h-full"
                    style={{ width: `${width}%`, backgroundColor: categoryColor(row.category, categories) }}
                  />
                </div>
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

function PeopleTable({
  people,
  figures,
  totals,
  period,
}: {
  people: PersonCashflow[];
  figures: PersonPeriodTotals[];
  totals: PeriodTotals;
  period: Period;
}) {
  const { t, locale } = useI18n();
  return (
    <section className="min-w-0 rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <h2 className="font-serif text-xl tracking-tight">{t("cashflow.byPersonTitle")}</h2>
      <div className="relative mt-4 min-w-0 overflow-x-auto">
        <table className="w-full min-w-[860px] border-collapse text-left text-sm">
          <thead className="text-xs uppercase tracking-[0.12em] text-muted">
            <tr className="border-b border-line">
              <th className="py-2 pr-3 font-semibold">{t("cashflowEntry.person")}</th>
              <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.salaryAndAllowance")}</th>
              <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.incomeShare")}</th>
              <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.taxShare")}</th>
              <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.expenseShare")}</th>
              <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.savingsShare")}</th>
              <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.freeShare")}</th>
              <th className="py-2 font-semibold">{t("cashflow.distributionTitle")}</th>
            </tr>
          </thead>
          <tbody>
            {people.map((person) => {
              const row = figures.find((item) => item.memberId === person.memberId);
              return row ? (
                <PersonRow key={person.memberId} person={person} figures={row} period={period} locale={locale} />
              ) : null;
            })}
            <tr className="bg-sand/50 font-semibold">
              <td className="py-2.5 pr-3">{t("cashflow.householdRow")}</td>
              <td className="py-2.5 pr-3 text-right">
                <Money value={totals.income} />
              </td>
              <td className="py-2.5 pr-3 text-right">
                <Money value={totals.income} />
                <span className="ml-2 text-xs text-muted">100%</span>
              </td>
              <td className="py-2.5 pr-3 text-right">
                <Money value={totals.taxes} />
                <span className="ml-2 text-xs text-muted">
                  {totals.taxesSharePct ? formatPercent(locale, totals.taxesSharePct) : ""}
                </span>
              </td>
              <td className="py-2.5 pr-3 text-right">
                <Money value={totals.expenses} />
              </td>
              <td className="py-2.5 pr-3 text-right">
                <Money value={totals.savings} />
              </td>
              <td className="py-2.5 pr-3 text-right">
                <Money value={totals.free} />
              </td>
              <td className="py-2.5">
                <MiniBar
                  taxPct={totals.taxesSharePct ?? "0"}
                  expensePct={totals.expenseSharePct ?? "0"}
                  savingPct={totals.savingsSharePct ?? "0"}
                  freePct={totals.freeSharePct ?? "0"}
                />
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </section>
  );
}

/** One person's figures. An amount without an exchange rate is shown as zero, unknown income stays open. */
function PersonRow({
  person,
  figures,
  period,
  locale,
}: {
  person: PersonCashflow;
  figures: PersonPeriodTotals;
  period: Period;
  locale: Locale;
}) {
  const { t } = useI18n();
  const isYear = period === "year";
  const allowance = scaleValue(person.allowanceMonthly, period);
  const extra = person.yearEndExtraBase;
  return (
    <tr className="border-b border-line/70">
      <td className="py-2.5 pr-3">{memberLabel(locale, person.name)}</td>
      <td className="py-2.5 pr-3 text-right">
        <div>
          <Money value={isYear ? annualSalary(person) : person.monthlyNetBase} />
        </div>
        {isPositive(allowance) ? (
          <div className="text-xs text-muted">
            {t("cashflow.allowanceLine", { amount: formatMoney(locale, allowance) })}
          </div>
        ) : null}
        {isYear && isPositive(extra) ? (
          <div className="text-xs text-muted">
            {t("cashflow.personYearEnd", { amount: formatMoney(locale, extra) })}
          </div>
        ) : null}
      </td>
      <td className="py-2.5 pr-3 text-right">
        <Money value={figures.income ?? person.regularMonthlyIncome} />
        <span className="ml-2 text-xs text-muted">
          {figures.incomeSharePct ? formatPercent(locale, figures.incomeSharePct) : ""}
        </span>
      </td>
      <td className="py-2.5 pr-3 text-right">
        <Money value={figures.taxes ?? "0"} />
        <span className="ml-2 text-xs text-muted">
          {figures.taxesRatePct ? formatPercent(locale, figures.taxesRatePct) : ""}
        </span>
      </td>
      <td className="py-2.5 pr-3 text-right">
        <Money value={figures.expenses ?? "0"} />
        <span className="ml-2 text-xs text-muted">
          {figures.expenseRatePct ? formatPercent(locale, figures.expenseRatePct) : ""}
        </span>
      </td>
      <td className="py-2.5 pr-3 text-right">
        <Money value={figures.savings ?? "0"} />
        <span className="ml-2 text-xs text-muted">
          {figures.savingsRatePct ? formatPercent(locale, figures.savingsRatePct) : ""}
        </span>
      </td>
      <td className="py-2.5 pr-3 text-right">
        <Money value={figures.free ?? "0"} />
        <span className="ml-2 text-xs text-muted">
          {figures.freeRatePct ? formatPercent(locale, figures.freeRatePct) : ""}
        </span>
      </td>
      <td className="py-2.5">
        <MiniBar
          taxPct={figures.taxesRatePct ?? "0"}
          expensePct={figures.expenseRatePct ?? "0"}
          savingPct={figures.savingsRatePct ?? "0"}
          freePct={figures.freeRatePct ?? "0"}
        />
      </td>
    </tr>
  );
}

function MiniBar({
  taxPct,
  expensePct,
  savingPct,
  freePct,
}: {
  taxPct: string;
  expensePct: string;
  savingPct: string;
  freePct: string;
}) {
  return (
    <div className="flex h-2 min-w-24 overflow-hidden rounded-full bg-sand">
      <span className="bg-tax" style={{ width: `${Math.max(0, Number(taxPct))}%` }} />
      <span className="bg-clay/80" style={{ width: `${Math.max(0, Number(expensePct))}%` }} />
      <span className="bg-pine-fill" style={{ width: `${Math.max(0, Number(savingPct))}%` }} />
      <span className="bg-gold/80" style={{ width: `${Math.max(0, Number(freePct))}%` }} />
    </div>
  );
}

function EntryTable({
  rows,
  categories,
  membersById,
  period,
  empty,
  onEdit,
  onDelete,
}: {
  rows: Array<RecurringExpenseView | RecurringSavingView | RecurringTaxView>;
  categories: CashflowCategory[];
  membersById: Map<number, FamilyMember>;
  period: Period;
  empty: string;
  onEdit?: (row: RecurringExpenseView | RecurringSavingView | RecurringTaxView) => void;
  onDelete?: (id: number) => void;
}) {
  const { t, locale } = useI18n();
  if (rows.length === 0) {
    return <p className="mt-6 text-sm text-muted">{empty}</p>;
  }
  return (
    <div className="relative mt-4 min-w-0 overflow-x-auto">
      <table className="w-full min-w-[760px] border-collapse text-left text-sm">
        <thead className="text-xs uppercase tracking-[0.12em] text-muted">
          <tr className="border-b border-line">
            <th className="py-2 pr-3 font-semibold">{t("cashflow.name")}</th>
            <th className="py-2 pr-3 font-semibold">{t("cashflow.category")}</th>
            <th className="py-2 pr-3 font-semibold">{t("cashflow.owner")}</th>
            <th className="py-2 pr-3 font-semibold">{t("cashflow.frequency")}</th>
            <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.original")}</th>
            <th className="py-2 pr-3 text-right font-semibold">
              {period === "year" ? t("cashflow.perYear") : t("cashflow.perMonth")}
            </th>
            <th className="py-2 font-semibold">
              {onEdit ? <span className="sr-only">{t("cashflow.edit")}</span> : null}
            </th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => {
            const owner = row.ownerId == null ? undefined : membersById.get(row.ownerId);
            return (
              <tr key={row.id} className="border-b border-line/70 last:border-0">
                <td className="py-2.5 pr-3 font-medium">{row.name}</td>
                <td className="py-2.5 pr-3">{categoryLabel(t, row.category, categories)}</td>
                <td className="py-2.5 pr-3">{owner ? memberLabel(locale, owner.name) : t("common.notAvailable")}</td>
                <td className="py-2.5 pr-3">{frequencyLabel(t, row.frequency)}</td>
                <td className="py-2.5 pr-3 text-right">
                  <Money value={row.amount} /> {row.currency}
                </td>
                <td className="py-2.5 pr-3 text-right">
                  <Money value={period === "year" ? row.annualBase : row.monthlyBase} />
                </td>
                <td className="py-2.5 text-right">
                  <div className="flex justify-end gap-2">
                    {onEdit ? (
                      <button type="button" onClick={() => onEdit(row)} className="text-sm font-semibold text-pine">
                        {t("cashflow.edit")}
                      </button>
                    ) : null}
                    {onDelete ? (
                      <button type="button" onClick={() => onDelete(row.id)} className="text-sm font-semibold text-clay">
                        {t("cashflow.delete")}
                      </button>
                    ) : null}
                  </div>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function IncomeTable({
  people,
  incomes,
  period,
  onEdit,
}: {
  people: PersonCashflow[];
  incomes: MemberIncomeView[];
  period: Period;
  onEdit?: (memberId: number) => void;
}) {
  const { t, locale } = useI18n();
  return (
    <div className="relative mt-4 min-w-0 overflow-x-auto">
      <table className="w-full min-w-[640px] border-collapse text-left text-sm">
        <thead className="text-xs uppercase tracking-[0.12em] text-muted">
          <tr className="border-b border-line">
            <th className="py-2 pr-3 font-semibold">{t("cashflowEntry.person")}</th>
            <th className="py-2 pr-3 text-right font-semibold">{t("cashflowEntry.salaryNet")}</th>
            <th className="py-2 pr-3 text-right font-semibold">{t("cashflowEntry.allowance")}</th>
            <th className="py-2 pr-3 text-right font-semibold">{t("cashflow.months")}</th>
            <th className="py-2 font-semibold">
              {onEdit ? <span className="sr-only">{t("cashflow.edit")}</span> : null}
            </th>
          </tr>
        </thead>
        <tbody>
          {people.map((person) => {
            const stored = incomes.find((income) => income.memberId === person.memberId);
            const extra = person.yearEndExtraBase;
            const monthlyIncome = person.regularMonthlyIncome ?? person.monthlyNetBase;
            return (
              <tr key={person.memberId} className="border-b border-line/70">
                <td className="py-2.5 pr-3">
                  <div>{memberLabel(locale, person.name)}</div>
                  <div className="text-xs text-muted">
                    <Money value={period === "year" ? (person.incomeAnnual ?? monthlyIncome) : monthlyIncome} />
                  </div>
                  {period === "year" && isPositive(extra) ? (
                    <div className="text-xs text-muted">
                      {t("cashflow.personYearEnd", { amount: formatMoney(locale, extra) })}
                    </div>
                  ) : null}
                </td>
                <td className="py-2.5 pr-3 text-right">
                  <Money value={person.monthlyNetBase} />
                </td>
                <td className="py-2.5 pr-3 text-right">
                  <Money value={stored?.monthlyAllowance ?? person.monthlyAllowance} />
                </td>
                <td className="py-2.5 pr-3 text-right">{person.salaryMonths}</td>
                <td className="py-2.5 text-right">
                  {onEdit ? (
                    <button type="button" onClick={() => onEdit(person.memberId)} className="text-sm font-semibold text-pine">
                      {t("cashflow.edit")}
                    </button>
                  ) : null}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function ModeButton({ active, label, onClick }: { active: boolean; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={`rounded-full px-3 py-1 text-xs font-semibold ${
        active ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
      }`}
    >
      {label}
    </button>
  );
}

function TabButton({ active, label, onClick }: { active: boolean; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={`min-h-10 rounded-full px-3 py-1 text-xs font-semibold ${
        active ? "bg-pine-fill text-white" : "bg-sand text-muted"
      }`}
    >
      {label}
    </button>
  );
}

function frequencyLabel(t: (key: MessageKey) => string, frequency: string): string {
  const key = FREQUENCY_KEYS[frequency];
  return key ? t(key) : frequency;
}

/**
 * Household figures of one period. Taxes or savings without an exchange rate
 * count as zero, so the household still sees what is left of the known amounts.
 */
function shownTotals(view: CashflowView, isYear: boolean): PeriodTotals {
  const totals = isYear ? view.householdAnnual : view.householdMonthly;
  if (totals.free !== null) {
    return totals;
  }
  const known = periodTotals(
    totals.income ?? (isYear ? scaleValue(view.householdMonthly.income, "year") : null),
    totals.expenses,
    totals.savings ?? "0",
    totals.taxes ?? "0",
    totals.thirteenthSalaryBase,
    totals.annualBonusBase,
    totals.yearEndExtraBase,
  );
  // The month leaves the shares of such an amount open.
  return isYear ? known : { ...known, savingsSharePct: totals.savingsSharePct, freeSharePct: totals.freeSharePct };
}

/** A monthly amount in the chosen period. */
function scaleValue(value: string | null, period: Period): string | null {
  return value === null || period === "month" ? value : multiplyByTwelve(value);
}

/** Added up, so a monthly amount keeps every digit. */
function multiplyByTwelve(value: string): string {
  let total = "0";
  for (let index = 0; index < 12; index += 1) {
    total = addDecimal(total, value);
  }
  return total;
}

/** Twelve salaries plus the 13th salary and the bonus. */
function annualSalary(person: PersonCashflow): string | null {
  if (person.monthlyNetBase === null) {
    return null;
  }
  const regular = multiplyByTwelve(person.monthlyNetBase);
  return addDecimal(addDecimal(regular, person.thirteenthSalaryBase ?? "0"), person.annualBonusNetBase ?? "0");
}

function isPositive(value: string | null): value is string {
  return value !== null && Number(value) > 0;
}

function shareHint(
  locale: Locale,
  t: (key: MessageKey, vars?: Record<string, string>) => string,
  share: string | null,
  afterTaxShare: string | null,
): string {
  if (!share) {
    return t("common.notAvailable");
  }
  const shareText = t("cashflow.shareOfIncome", { value: formatPercent(locale, share) });
  if (!afterTaxShare) {
    return shareText;
  }
  return t("cashflow.shareAndAfterTax", {
    share: shareText,
    afterTax: formatPercent(locale, afterTaxShare),
  });
}

function yearEndHint(
  isYear: boolean,
  totals: PeriodTotals,
  t: (key: MessageKey, vars?: Record<string, string>) => string,
  locale: Locale,
): string | null {
  if (!isYear || !isPositive(totals.yearEndExtraBase)) {
    return null;
  }
  const amount = formatMoney(locale, totals.yearEndExtraBase);
  const hasThirteenth = isPositive(totals.thirteenthSalaryBase);
  const hasBonus = isPositive(totals.annualBonusBase);
  if (hasThirteenth && hasBonus) {
    return `${t("cashflow.yearEndYearBoth", { amount })} · ${t("cashflow.yearEndYearFormula", { amount })}`;
  }
  if (hasThirteenth) {
    return t("cashflow.yearEndYearThirteenth", { amount });
  }
  return t("cashflow.yearEndYearBonus", { amount });
}

