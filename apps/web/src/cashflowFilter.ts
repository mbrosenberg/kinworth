/** Scope a cash-flow view to the household or one family member. */

import { addDecimal, subtractDecimal } from "./decimal";
import { sanitizePersonFilter } from "./personFilter";
import type {
  CashflowView,
  CategoryBreakdown,
  FamilyMember,
  HouseholdTotals,
  PeriodTotals,
  PersonCashflow,
  PersonPeriodTotals,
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

  const people = cashflow.people.filter((person) => person.memberId === ownerId);
  const expenses = cashflow.expenses.filter(
    (expense) =>
      expense.ownerId === ownerId && !isSharedExpense(expense.ownerId, cashflow.members),
  );
  const savings = (cashflow.savings ?? [])
    .map((saving) => allocationForPerson(saving, ownerId))
    .filter((saving): saving is RecurringSavingView => saving !== null);
  const taxes = (cashflow.taxes ?? [])
    .map((tax) => allocationForPerson(tax, ownerId))
    .filter((tax): tax is RecurringTaxView => tax !== null);
  const monthlyExpenses = sumAvailable(expenses.map((expense) => expense.monthlyBase));
  const monthlySavings = sumAvailable(savings.map((saving) => saving.monthlyBase));
  const monthlyTaxes = sumAvailable(taxes.map((tax) => tax.monthlyBase));
  const annualExpenses = monthlyExpenses === null ? null : multiplyDecimal(monthlyExpenses, "12");
  const householdBase = householdTotals(people, monthlyExpenses, annualExpenses, false);
  const householdIncl = householdTotals(people, monthlyExpenses, annualExpenses, true);
  const incomeMonthly = householdBase.monthlyNetIncome;
  const thirteenthSalaryBase = sumAvailable(people.map((person) => thirteenthSalaryOf(person)));
  const annualBonusBase = sumAvailable(people.map((person) => person.annualBonusNetBase));
  const yearEndExtraBase = addOptional(thirteenthSalaryBase, annualBonusBase);
  const incomeAnnual = addOptional(
    incomeMonthly === null ? null : multiplyDecimal(incomeMonthly, "12"),
    yearEndExtraBase,
  );
  const savingsAnnual = monthlySavings === null ? null : multiplyDecimal(monthlySavings, "12");
  const taxesAnnual = monthlyTaxes === null ? null : multiplyDecimal(monthlyTaxes, "12");
  const scopedPeople = people.map((person) =>
    scopePerson(person, monthlyExpenses, monthlySavings, monthlyTaxes, incomeMonthly, incomeAnnual),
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
    categories: categoryBreakdown(expenses, monthlyExpenses, cashflow.expenseCategories ?? []),
    expenseCategoryBreakdown: categoryBreakdown(
      expenses,
      monthlyExpenses,
      cashflow.expenseCategories ?? [],
    ),
    savingCategoryBreakdown: categoryBreakdown(
      savings,
      monthlySavings,
      cashflow.savingCategories ?? [],
    ),
    taxCategoryBreakdown: categoryBreakdown(
      taxes,
      monthlyTaxes,
      cashflow.taxCategories ?? [],
    ),
    incomeMonthly,
    allowanceMonthly: sumAvailable(
      people.map((person) => person.allowanceMonthly ?? person.monthlyAllowanceBase ?? "0"),
    ),
    expensesMonthly: monthlyExpenses,
    taxesMonthly: monthlyTaxes,
    savingsMonthly: monthlySavings,
    freeMonthly: householdMonthly.free,
    incomeAfterTaxMonthly: householdMonthly.incomeAfterTax ?? null,
    taxesSharePct: householdMonthly.taxesSharePct ?? null,
    expenseSharePct: householdMonthly.expenseSharePct,
    savingsSharePct: householdMonthly.savingsSharePct,
    freeSharePct: householdMonthly.freeSharePct,
    expenseAfterTaxPct: householdMonthly.expenseAfterTaxPct ?? null,
    savingsAfterTaxPct: householdMonthly.savingsAfterTaxPct ?? null,
    thirteenthSalaryBase,
    annualBonusBase,
    yearEndExtraBase,
    incomeAnnual,
    expensesAnnual: annualExpenses,
    taxesAnnual,
    savingsAnnual,
    freeAnnual: householdAnnual.free,
    incomeAfterTaxAnnual: householdAnnual.incomeAfterTax ?? null,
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

function householdTotals(
  people: PersonCashflow[],
  monthlyExpenses: string | null,
  annualExpenses: string | null,
  includeExtra: boolean,
): HouseholdTotals {
  const monthlySalary = sumAvailable(people.map((person) => person.monthlyNetBase));
  const monthlyAllowance = sumAvailable(
    people.map((person) => person.allowanceMonthly ?? person.monthlyAllowanceBase ?? "0"),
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

function scopePerson(
  person: PersonCashflow,
  monthlyExpenses: string | null,
  monthlySavings: string | null,
  monthlyTaxes: string | null,
  householdMonthlyIncome: string | null,
  householdAnnualIncome: string | null,
): PersonCashflow {
  const incomeMonthly = regularMonthlyIncome(person);
  const yearEndExtra = yearEndExtraOf(person);
  const incomeAfterTaxMonthly =
    incomeMonthly === null || monthlyTaxes === null ? null : subtractDecimal(incomeMonthly, monthlyTaxes);
  const freeMonthly =
    incomeMonthly === null || monthlyTaxes === null || monthlyExpenses === null || monthlySavings === null
      ? null
      : subtractDecimal(
          subtractDecimal(subtractDecimal(incomeMonthly, monthlyTaxes), monthlyExpenses),
          monthlySavings,
        );
  const incomeAnnual = addOptional(
    incomeMonthly === null ? null : multiplyDecimal(incomeMonthly, "12"),
    yearEndExtra,
  );
  const expensesAnnual = monthlyExpenses === null ? null : multiplyDecimal(monthlyExpenses, "12");
  const savingsAnnual = monthlySavings === null ? null : multiplyDecimal(monthlySavings, "12");
  const taxesAnnual = monthlyTaxes === null ? null : multiplyDecimal(monthlyTaxes, "12");
  const incomeAfterTaxAnnual =
    incomeAnnual === null || taxesAnnual === null ? null : subtractDecimal(incomeAnnual, taxesAnnual);
  const freeAnnual =
    incomeAnnual === null || taxesAnnual === null || expensesAnnual === null || savingsAnnual === null
      ? null
      : subtractDecimal(
          subtractDecimal(subtractDecimal(incomeAnnual, taxesAnnual), expensesAnnual),
          savingsAnnual,
        );
  return {
    ...person,
    salaryNetMonthly: person.monthlyNetBase,
    allowanceMonthly: person.allowanceMonthly ?? person.monthlyAllowanceBase ?? "0",
    totalIncomeMonthly: incomeMonthly,
    regularMonthlyIncome: incomeMonthly,
    thirteenthSalaryBase: thirteenthSalaryOf(person),
    yearEndExtraBase: yearEndExtra,
    expensesMonthly: monthlyExpenses,
    taxesMonthly: monthlyTaxes,
    savingsMonthly: monthlySavings,
    freeMonthly,
    incomeAfterTaxMonthly,
    incomeSharePct: shareOf(incomeMonthly, householdMonthlyIncome),
    taxesRatePct: shareOf(monthlyTaxes, incomeMonthly),
    expenseRatePct: shareOf(monthlyExpenses, incomeMonthly),
    expenseAfterTaxPct: shareOfAfterTax(monthlyExpenses, incomeAfterTaxMonthly),
    savingsRatePct: shareOf(monthlySavings, incomeMonthly),
    savingsAfterTaxPct: shareOfAfterTax(monthlySavings, incomeAfterTaxMonthly),
    freeRatePct: shareOf(freeMonthly, incomeMonthly),
    incomeAnnual,
    expensesAnnual,
    taxesAnnual,
    savingsAnnual,
    freeAnnual,
    incomeAfterTaxAnnual,
    incomeShareAnnualPct: shareOf(incomeAnnual, householdAnnualIncome),
    taxesRateAnnualPct: shareOf(taxesAnnual, incomeAnnual),
    expenseRateAnnualPct: shareOf(expensesAnnual, incomeAnnual),
    expenseAfterTaxAnnualPct: shareOfAfterTax(expensesAnnual, incomeAfterTaxAnnual),
    savingsRateAnnualPct: shareOf(savingsAnnual, incomeAnnual),
    savingsAfterTaxAnnualPct: shareOfAfterTax(savingsAnnual, incomeAfterTaxAnnual),
    freeRateAnnualPct: shareOf(freeAnnual, incomeAnnual),
  };
}

function regularMonthlyIncome(person: PersonCashflow): string | null {
  if (person.regularMonthlyIncome != null) {
    return person.regularMonthlyIncome;
  }
  if (person.totalIncomeMonthly != null) {
    return person.totalIncomeMonthly;
  }
  return addOptional(
    person.monthlyNetBase,
    person.allowanceMonthly ?? person.monthlyAllowanceBase ?? "0",
  );
}

function thirteenthSalaryOf(person: PersonCashflow): string | null {
  if (person.thirteenthSalaryBase != null) {
    return person.thirteenthSalaryBase;
  }
  if (person.monthlyNetBase === null) {
    return null;
  }
  return person.salaryMonths === 13 ? person.monthlyNetBase : "0";
}

function yearEndExtraOf(person: PersonCashflow): string | null {
  if (person.yearEndExtraBase != null) {
    return person.yearEndExtraBase;
  }
  return addOptional(thirteenthSalaryOf(person), person.annualBonusNetBase);
}

function periodTotals(
  income: string | null,
  expenses: string | null,
  savings: string | null,
  taxes: string | null,
  thirteenthSalaryBase: string | null,
  annualBonusBase: string | null,
  yearEndExtraBase: string | null,
): PeriodTotals {
  const incomeAfterTax = income === null || taxes === null ? null : subtractDecimal(income, taxes);
  const free =
    income === null || taxes === null || expenses === null || savings === null
      ? null
      : subtractDecimal(subtractDecimal(subtractDecimal(income, taxes), expenses), savings);
  return {
    income,
    taxes,
    expenses,
    savings,
    free,
    incomeAfterTax,
    taxesSharePct: shareOf(taxes, income),
    expenseSharePct: shareOf(expenses, income),
    savingsSharePct: shareOf(savings, income),
    freeSharePct: shareOf(free, income),
    expenseAfterTaxPct: shareOfAfterTax(expenses, incomeAfterTax),
    savingsAfterTaxPct: shareOfAfterTax(savings, incomeAfterTax),
    thirteenthSalaryBase,
    annualBonusBase,
    yearEndExtraBase,
  };
}

function peoplePeriod(people: PersonCashflow[], annual: boolean): PersonPeriodTotals[] {
  return people.map((person) => ({
    memberId: person.memberId,
    name: person.name,
    income: annual ? (person.incomeAnnual ?? null) : (person.totalIncomeMonthly ?? null),
    taxes: annual ? (person.taxesAnnual ?? null) : (person.taxesMonthly ?? null),
    expenses: annual ? (person.expensesAnnual ?? null) : (person.expensesMonthly ?? null),
    savings: annual ? (person.savingsAnnual ?? null) : (person.savingsMonthly ?? null),
    free: annual ? (person.freeAnnual ?? null) : (person.freeMonthly ?? null),
    incomeAfterTax: annual ? (person.incomeAfterTaxAnnual ?? null) : (person.incomeAfterTaxMonthly ?? null),
    incomeSharePct: annual ? (person.incomeShareAnnualPct ?? null) : (person.incomeSharePct ?? null),
    taxesRatePct: annual ? (person.taxesRateAnnualPct ?? null) : (person.taxesRatePct ?? null),
    expenseRatePct: annual ? (person.expenseRateAnnualPct ?? null) : (person.expenseRatePct ?? null),
    savingsRatePct: annual ? (person.savingsRateAnnualPct ?? null) : (person.savingsRatePct ?? null),
    freeRatePct: annual ? (person.freeRateAnnualPct ?? null) : (person.freeRatePct ?? null),
    expenseAfterTaxPct: annual ? (person.expenseAfterTaxAnnualPct ?? null) : (person.expenseAfterTaxPct ?? null),
    savingsAfterTaxPct: annual ? (person.savingsAfterTaxAnnualPct ?? null) : (person.savingsAfterTaxPct ?? null),
    thirteenthSalaryBase: person.thirteenthSalaryBase ?? null,
    annualBonusBase: person.annualBonusNetBase,
    yearEndExtraBase: person.yearEndExtraBase ?? null,
  }));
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

function shareOf(part: string | null, whole: string | null): string | null {
  if (part === null || whole === null || isZero(whole)) {
    return null;
  }
  return multiplyDecimal(divideDecimal(part, whole), "100");
}

function shareOfAfterTax(part: string | null, afterTax: string | null): string | null {
  if (part === null || afterTax === null || isZero(afterTax) || afterTax.startsWith("-")) {
    return null;
  }
  return multiplyDecimal(divideDecimal(part, afterTax), "100");
}

function addOptional(left: string | null, right: string | null): string | null {
  if (left === null || right === null) {
    return null;
  }
  return addDecimal(left, right);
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

function isZero(value: string): boolean {
  return value === "0" || value === "-0" || /^-?0\.0+$/.test(value);
}

function multiplyDecimal(left: string, right: string): string {
  return fromScaled(toScaled(left, 8) * toScaled(right, 8), 16);
}

function divideDecimal(left: string, right: string): string {
  const scale = 8;
  const numerator = toScaled(left, scale) * 10n ** BigInt(scale);
  const denominator = toScaled(right, scale);
  return fromScaled(numerator / denominator, scale);
}

function toScaled(value: string, scale: number): bigint {
  const negative = value.startsWith("-");
  const unsigned = negative ? value.slice(1) : value;
  const [whole, fraction = ""] = unsigned.split(".");
  const digits = `${whole}${fraction.padEnd(scale, "0").slice(0, scale)}`.replace(/^0+(?=\d)/, "") || "0";
  const scaled = BigInt(digits);
  return negative ? -scaled : scaled;
}

function fromScaled(value: bigint, scale: number): string {
  const negative = value < 0n;
  let digits = (negative ? -value : value).toString();
  if (scale > 0) {
    digits = digits.padStart(scale + 1, "0");
    const whole = digits.slice(0, -scale).replace(/^0+(?=\d)/, "") || "0";
    const fraction = digits.slice(-scale).replace(/0+$/, "");
    const body = fraction.length > 0 ? `${whole}.${fraction}` : whole;
    return negative && body !== "0" ? `-${body}` : body;
  }
  const body = digits.replace(/^0+(?=\d)/, "") || "0";
  return negative && body !== "0" ? `-${body}` : body;
}
