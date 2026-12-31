/** Scope a cash-flow view to the household or one family member. */

import { addOptional, peoplePeriod, periodTotals, personFigures, shareOf } from "./cashflowMath";
import { addDecimal, multiplyDecimal, subtractDecimal } from "./decimal";
import { sanitizePersonFilter } from "./personFilter";
import type {
  CashflowView,
  CategoryBreakdown,
  FamilyMember,
  HouseholdTotals,
  PersonCashflow,
  RecurringSavingView,
  RecurringTaxView,
} from "./types";

/** True when the expense is household-shared rather than owned by one person. */
export function isSharedExpense(
  ownerId: number | null | undefined,
  members: FamilyMember[],
): boolean {
  if (ownerId == null) {
    return true;
  }
  return members.some((member) => member.id === ownerId && member.kind === "joint");
}

/**
 * Keep the household cash-flow view for Alle. For a single member, keep only
 * that member's income, personal expenses, taxes, and savings share, then recompute totals.
 * Shared expenses stay in the household view.
 */
export function filterCashflowForPerson(
  cashflow: CashflowView,
  personFilter: number | null,
): CashflowView {
  const ownerId = sanitizePersonFilter(personFilter, cashflow.members);
  if (ownerId === null) {
    return cashflow;
  }

  const people = cashflow.people.filter((person) => person.memberId === ownerId).map(withKnownIncome);
  const expenses = cashflow.expenses.filter(
    (expense) =>
      expense.ownerId === ownerId && !isSharedExpense(expense.ownerId, cashflow.members),
  );
  const savings = cashflow.savings
    .map((saving) => allocationForPerson(saving, ownerId))
    .filter((saving): saving is RecurringSavingView => saving !== null);
  const taxes = cashflow.taxes
    .map((tax) => allocationForPerson(tax, ownerId))
    .filter((tax): tax is RecurringTaxView => tax !== null);
  const monthlyExpenses = sumAvailable(expenses.map((expense) => expense.monthlyBase));
  const monthlySavings = sumAvailable(savings.map((saving) => saving.monthlyBase));
  const monthlyTaxes = sumAvailable(taxes.map((tax) => tax.monthlyBase));
  const annualExpenses = monthlyExpenses === null ? null : multiplyDecimal(monthlyExpenses, "12");
  const householdBase = householdTotals(people, monthlyExpenses, annualExpenses, false);
  const householdIncl = householdTotals(people, monthlyExpenses, annualExpenses, true);
  const incomeMonthly = householdBase.monthlyNetIncome;
  const thirteenthSalaryBase = sumAvailable(people.map((person) => person.thirteenthSalaryBase));
  const annualBonusBase = sumAvailable(people.map((person) => person.annualBonusNetBase));
  const yearEndExtraBase = addOptional(thirteenthSalaryBase, annualBonusBase);
  const incomeAnnual = addOptional(
    incomeMonthly === null ? null : multiplyDecimal(incomeMonthly, "12"),
    yearEndExtraBase,
  );
  const savingsAnnual = monthlySavings === null ? null : multiplyDecimal(monthlySavings, "12");
  const taxesAnnual = monthlyTaxes === null ? null : multiplyDecimal(monthlyTaxes, "12");
  const scopedPeople = people.map((person) =>
    personFigures(person, monthlyExpenses, monthlySavings, monthlyTaxes, incomeMonthly, incomeAnnual),
  );
  const householdMonthly = periodTotals(
    incomeMonthly,
    monthlyExpenses,
    monthlySavings,
    monthlyTaxes,
    thirteenthSalaryBase,
    annualBonusBase,
    yearEndExtraBase,
  );
  const householdAnnual = periodTotals(
    incomeAnnual,
    annualExpenses,
    savingsAnnual,
    taxesAnnual,
    thirteenthSalaryBase,
    annualBonusBase,
    yearEndExtraBase,
  );

  return {
    ...cashflow,
    incomes: cashflow.incomes.filter((income) => income.memberId === ownerId),
    expenses,
    savings,
    taxes,
    people: scopedPeople,
    householdBase,
    householdIncl,
    householdMonthly,
    householdAnnual,
    peopleMonthly: peoplePeriod(scopedPeople, false),
    peopleAnnual: peoplePeriod(scopedPeople, true),
    expenseCategoryBreakdown: categoryBreakdown(
      expenses,
      monthlyExpenses,
      cashflow.expenseCategories,
    ),
    savingCategoryBreakdown: categoryBreakdown(
      savings,
      monthlySavings,
      cashflow.savingCategories,
    ),
    taxCategoryBreakdown: categoryBreakdown(
      taxes,
      monthlyTaxes,
      cashflow.taxCategories,
    ),
    allowanceMonthly: sumAvailable(
      people.map((person) => person.allowanceMonthly),
    ),
    missingFx:
      people.some((person) => person.missingFx) ||
      expenses.some((expense) => expense.missingFx) ||
      savings.some((saving) => saving.missingFx) ||
      taxes.some((tax) => tax.missingFx),
  };
}

function allocationForPerson<T extends RecurringSavingView>(row: T, ownerId: number): T | null {
  if (row.splits.length > 0) {
    const split = row.splits.find((item) => item.memberId === ownerId);
    if (!split) {
      return null;
    }
    return {
      ...row,
      amount: split.amount,
      monthlyNative: split.monthlyNative,
      monthlyBase: split.monthlyBase,
      amountBase: split.amountBase,
      annualNative: split.monthlyNative === null ? row.annualNative : multiplyDecimal(split.monthlyNative, "12"),
      annualBase: split.monthlyBase === null ? null : multiplyDecimal(split.monthlyBase, "12"),
      splits: [split],
    };
  }
  return row.ownerId === ownerId ? row : null;
}

/** An allowance without an exchange rate does not hide the salary. */
function withKnownIncome(person: PersonCashflow): PersonCashflow {
  const income = person.regularMonthlyIncome ?? person.monthlyNetBase;
  return {
    ...person,
    allowanceMonthly: person.allowanceMonthly ?? "0",
    totalIncomeMonthly: income,
    regularMonthlyIncome: income,
  };
}

function householdTotals(
  people: PersonCashflow[],
  monthlyExpenses: string | null,
  annualExpenses: string | null,
  includeExtra: boolean,
): HouseholdTotals {
  const monthlySalary = sumAvailable(people.map((person) => person.monthlyNetBase));
  const monthlyAllowance = sumAvailable(
    people.map((person) => person.allowanceMonthly),
  );
  const monthlyNetIncome =
    monthlySalary === null || monthlyAllowance === null
      ? null
      : addDecimal(monthlySalary, monthlyAllowance);
  const annualAllowance = monthlyAllowance === null ? null : multiplyDecimal(monthlyAllowance, "12");
  const annualGrossIncome = includeExtra
    ? sumAvailable(people.map((person) => person.annualGrossBase))
    : addOptional(
        sumAvailable(
          people.map((person) =>
            person.monthlyGrossBase === null ? null : multiplyDecimal(person.monthlyGrossBase, "12"),
          ),
        ),
        annualAllowance,
      );
  const annualNetIncome = includeExtra
    ? sumAvailable(people.map((person) => person.annualNetBase))
    : addOptional(
        sumAvailable(
          people.map((person) =>
            person.monthlyNetBase === null ? null : multiplyDecimal(person.monthlyNetBase, "12"),
          ),
        ),
        annualAllowance,
      );
  const monthlySurplus =
    monthlyNetIncome === null || monthlyExpenses === null
      ? null
      : subtractDecimal(monthlyNetIncome, monthlyExpenses);
  const savingsRatePct = shareOf(monthlySurplus, monthlyNetIncome);
  const annualSavings =
    annualNetIncome === null || annualExpenses === null
      ? null
      : subtractDecimal(annualNetIncome, annualExpenses);
  return {
    monthlyNetIncome,
    monthlyExpenses,
    monthlySurplus,
    savingsRatePct,
    annualGrossIncome,
    annualNetIncome,
    annualExpenses,
    annualSavings,
  };
}

function categoryBreakdown(
  rows: Array<{ category: string; monthlyBase: string | null }>,
  monthlyTotal: string | null,
  categories: Array<{ slug: string; isDefault: boolean }>,
): CategoryBreakdown[] {
  const byCategory = new Map<string, Array<string | null>>();
  for (const row of rows) {
    byCategory.set(row.category, [...(byCategory.get(row.category) ?? []), row.monthlyBase]);
  }
  const totals = new Map([...byCategory].map(([slug, values]) => [slug, sumAvailable(values)]));
  const breakdown: CategoryBreakdown[] = [];
  const known = categories.length > 0 ? categories.map((category) => category.slug) : [...totals.keys()];
  for (const slug of known) {
    if (!totals.has(slug)) {
      continue;
    }
    const monthlyBase = totals.get(slug) ?? null;
    breakdown.push({
      category: slug,
      monthlyBase,
      sharePct: shareOf(monthlyBase, monthlyTotal),
    });
  }
  for (const [slug, monthlyBase] of totals) {
    if (breakdown.some((row) => row.category === slug)) {
      continue;
    }
    breakdown.push({
      category: slug,
      monthlyBase,
      sharePct: shareOf(monthlyBase, monthlyTotal),
    });
  }
  return breakdown.sort((left, right) => Number(right.monthlyBase ?? "0") - Number(left.monthlyBase ?? "0"));
}

/**
 * Sum the amounts that have an exchange rate. The server totals the household
 * the same way, and `missingFx` marks the gap. Only a sum without any known
 * amount is unknown.
 */
function sumAvailable(values: Array<string | null>): string | null {
  const known = values.filter((value) => value !== null);
  if (known.length === 0 && values.length > 0) {
    return null;
  }
  return known.reduce((total, value) => addDecimal(total, value), "0");
}
