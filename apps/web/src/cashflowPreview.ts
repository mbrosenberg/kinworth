/** Synthetic cash-flow math for standalone preview mode. */

import { addDecimal, subtractDecimal } from "./decimal";
import {
  DEFAULT_EXPENSE_CATEGORIES,
  DEFAULT_SAVING_CATEGORIES,
  DEFAULT_TAX_CATEGORIES,
} from "./cashflowCategories";
import type {
  CashflowCategory,
  CashflowView,
  CategoryBreakdown,
  FamilyMember,
  HouseholdTotals,
  JointSplit,
  MemberIncomeView,
  PeriodTotals,
  PersonCashflow,
  PersonPeriodTotals,
  RecurringExpenseView,
  RecurringSavingView,
  RecurringTaxView,
  SplitShare,
} from "./types";

const TO_CHF: Record<string, string> = {
  CHF: "1",
  EUR: "0.95",
  USD: "0.90",
};

export interface StoredIncome {
  memberId: number;
  monthlyGross: string;
  monthlyNet: string;
  monthlyAllowance: string;
  salaryMonths: number;
  annualBonusGross: string;
  annualBonusNet: string;
  currency: string;
  updatedAt: string;
}

export interface StoredExpense {
  id: number;
  name: string;
  category: string;
  amount: string;
  currency: string;
  frequency: string;
  ownerId: number;
  notes: string | null;
  updatedAt: string;
}

export interface StoredSaving {
  id: number;
  name: string;
  category: string;
  amount: string;
  currency: string;
  frequency: string;
  ownerId: number;
  notes: string | null;
  updatedAt: string;
  splits: Array<{ memberId: number; amount: string }>;
}

export type StoredTax = StoredSaving;

export function computePreviewCashflow(
  members: FamilyMember[],
  incomes: StoredIncome[],
  expenses: StoredExpense[],
  baseCurrency: string,
  savings: StoredSaving[] = [],
  expenseCategories: CashflowCategory[] = DEFAULT_EXPENSE_CATEGORIES,
  savingCategories: CashflowCategory[] = DEFAULT_SAVING_CATEGORIES,
  taxes: StoredTax[] = [],
  taxCategories: CashflowCategory[] = DEFAULT_TAX_CATEGORIES,
): CashflowView {
  const peopleMembers = members.filter((member) => member.kind === "person");
  const people = peopleMembers.map((member) => personMetrics(member, incomes, baseCurrency));
  const expenseRows = expenses.map((expense) => expenseMetrics(expense, baseCurrency));
  const savingRows = savings.map((saving) => savingMetrics(saving, baseCurrency));
  const taxRows = taxes.map((tax) => savingMetrics(tax, baseCurrency));
  const monthlyExpenses = sumOptional(expenseRows.map((row) => row.monthlyBase));
  const annualExpenses = monthlyExpenses === null ? null : multiplyDecimal(monthlyExpenses, "12");
  const monthlySavings = sumOptional(savingRows.map((row) => row.monthlyBase));
  const monthlyTaxes = sumOptional(taxRows.map((row) => row.monthlyBase));
  const householdBase = householdTotals(people, monthlyExpenses, annualExpenses, false);
  const householdIncl = householdTotals(people, monthlyExpenses, annualExpenses, true);
  const categories = categoryBreakdown(
    expenseRows.map((row) => ({ category: row.category, monthlyBase: row.monthlyBase })),
    monthlyExpenses,
    expenseCategories,
  );
  const savingBreakdown = categoryBreakdown(
    savingRows.map((row) => ({ category: row.category, monthlyBase: row.monthlyBase })),
    monthlySavings,
    savingCategories,
  );
  const taxBreakdown = categoryBreakdown(
    taxRows.map((row) => ({ category: row.category, monthlyBase: row.monthlyBase })),
    monthlyTaxes,
    taxCategories,
  );
  const incomeMonthly = householdBase.monthlyNetIncome;
  fillPersonBreakdown(people, expenseRows, savingRows, taxRows, incomeMonthly);
  const joint = members.find((member) => member.kind === "joint");
  const jointMonthly =
    joint === undefined
      ? "0"
      : sumOptional(expenseRows.filter((row) => row.ownerId === joint.id).map((row) => row.monthlyBase));
  const allowanceMonthly = sumOptional(people.map((person) => person.allowanceMonthly ?? "0"));
  const thirteenthSalaryBase = sumOptional(people.map((person) => person.thirteenthSalaryBase ?? "0"));
  const annualBonusBase = sumOptional(people.map((person) => person.annualBonusNetBase ?? "0"));
  const yearEndExtraBase = addOptional(thirteenthSalaryBase, annualBonusBase);
  const incomeAnnual = addOptional(
    incomeMonthly === null ? null : multiplyDecimal(incomeMonthly, "12"),
    yearEndExtraBase,
  );
  const expensesAnnual = monthlyExpenses === null ? null : multiplyDecimal(monthlyExpenses, "12");
  const savingsAnnual = monthlySavings === null ? null : multiplyDecimal(monthlySavings, "12");
  const taxesAnnual = monthlyTaxes === null ? null : multiplyDecimal(monthlyTaxes, "12");
  fillPersonAnnualShares(people, incomeAnnual);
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
    expensesAnnual,
    savingsAnnual,
    taxesAnnual,
    thirteenthSalaryBase,
    annualBonusBase,
    yearEndExtraBase,
  );
  return {
    baseCurrency,
    members,
    incomes: incomes.map(toIncomeView),
    expenses: expenseRows,
    savings: savingRows,
    taxes: taxRows,
    people,
    householdBase,
    householdIncl,
    householdMonthly,
    householdAnnual,
    peopleMonthly: peoplePeriod(people, false),
    peopleAnnual: peoplePeriod(people, true),
    categories,
    expenseCategories,
    savingCategories,
    taxCategories,
    expenseCategoryBreakdown: categories,
    savingCategoryBreakdown: savingBreakdown,
    taxCategoryBreakdown: taxBreakdown,
    jointSplitBase: jointSplit(people, jointMonthly, false),
    jointSplitIncl: jointSplit(people, jointMonthly, true),
    incomeMonthly,
    allowanceMonthly,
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
    expensesAnnual,
    taxesAnnual,
    savingsAnnual,
    freeAnnual: householdAnnual.free,
    incomeAfterTaxAnnual: householdAnnual.incomeAfterTax ?? null,
    missingFx:
      people.some((person) => person.missingFx) ||
      expenseRows.some((row) => row.missingFx) ||
      savingRows.some((row) => row.missingFx) ||
      taxRows.some((row) => row.missingFx),
  };
}

function personMetrics(
  member: FamilyMember,
  incomes: StoredIncome[],
  baseCurrency: string,
): PersonCashflow {
  const stored = incomes.find((income) => income.memberId === member.id);
  const income = stored ?? {
    memberId: member.id,
    monthlyGross: "0",
    monthlyNet: "0",
    monthlyAllowance: "0",
    salaryMonths: 12,
    annualBonusGross: "0",
    annualBonusNet: "0",
    currency: "CHF",
    updatedAt: "",
  };
  const monthlyGrossBase = convertToBase(income.monthlyGross, income.currency, baseCurrency);
  const monthlyNetBase = convertToBase(income.monthlyNet, income.currency, baseCurrency);
  const monthlyAllowanceBase = convertToBase(income.monthlyAllowance ?? "0", income.currency, baseCurrency);
  const annualBonusGrossBase = convertToBase(income.annualBonusGross, income.currency, baseCurrency);
  const annualBonusNetBase = convertToBase(income.annualBonusNet, income.currency, baseCurrency);
  const annualAllowance = monthlyAllowanceBase === null ? null : multiplyDecimal(monthlyAllowanceBase, "12");
  const annualGrossBase = addOptional(
    addOptional(
      monthlyGrossBase === null ? null : multiplyDecimal(monthlyGrossBase, String(income.salaryMonths)),
      annualBonusGrossBase,
    ),
    annualAllowance,
  );
  const salaryAnnualNet = addOptional(
    monthlyNetBase === null ? null : multiplyDecimal(monthlyNetBase, String(income.salaryMonths)),
    annualBonusNetBase,
  );
  const annualNetBase = addOptional(salaryAnnualNet, annualAllowance);
  const avgMonthlyNetBase = annualNetBase === null ? null : divideDecimal(annualNetBase, "12");
  const thirteenthSalaryBase = income.salaryMonths === 13 ? monthlyNetBase : monthlyNetBase === null ? null : "0";
  const thirteenthSalaryGrossBase =
    income.salaryMonths === 13 ? monthlyGrossBase : monthlyGrossBase === null ? null : "0";
  const yearEndExtraBase = addOptional(thirteenthSalaryBase, annualBonusNetBase);
  const regularMonthlyIncome = addOptional(monthlyNetBase, monthlyAllowanceBase);
  const deductionRatePct =
    annualGrossBase === null || annualNetBase === null || annualGrossBase === "0"
      ? null
      : multiplyDecimal(divideDecimal(subtract(annualGrossBase, annualNetBase), annualGrossBase), "100");
  return {
    memberId: member.id,
    name: member.name,
    kind: member.kind,
    currency: income.currency,
    monthlyGross: income.monthlyGross,
    monthlyNet: income.monthlyNet,
    monthlyAllowance: income.monthlyAllowance ?? "0",
    salaryMonths: income.salaryMonths,
    annualBonusGross: income.annualBonusGross,
    annualBonusNet: income.annualBonusNet,
    monthlyGrossBase,
    monthlyNetBase,
    monthlyAllowanceBase,
    annualBonusGrossBase,
    annualBonusNetBase,
    annualGrossBase,
    annualNetBase,
    avgMonthlyNetBase,
    deductionRatePct,
    salaryNetMonthly: monthlyNetBase,
    allowanceMonthly: monthlyAllowanceBase,
    totalIncomeMonthly: regularMonthlyIncome,
    regularMonthlyIncome,
    thirteenthSalaryBase,
    thirteenthSalaryGrossBase,
    yearEndExtraBase,
    missingFx:
      stored !== undefined &&
      (monthlyGrossBase === null ||
        monthlyNetBase === null ||
        annualBonusGrossBase === null ||
        annualBonusNetBase === null),
    hasIncome: stored !== undefined,
  };
}

function expenseMetrics(expense: StoredExpense, baseCurrency: string): RecurringExpenseView {
  const monthlyNative = monthlyEquivalent(expense.amount, expense.frequency);
  const annualNative = multiplyDecimal(monthlyNative, "12");
  const amountBase = convertToBase(expense.amount, expense.currency, baseCurrency);
  const monthlyBase = convertToBase(monthlyNative, expense.currency, baseCurrency);
  const annualBase = convertToBase(annualNative, expense.currency, baseCurrency);
  return {
    id: expense.id,
    name: expense.name,
    category: expense.category,
    amount: expense.amount,
    currency: expense.currency,
    frequency: expense.frequency,
    ownerId: expense.ownerId,
    notes: expense.notes,
    monthlyNative,
    annualNative,
    amountBase,
    monthlyBase,
    annualBase,
    missingFx: amountBase === null || monthlyBase === null || annualBase === null,
  };
}

function householdTotals(
  people: PersonCashflow[],
  monthlyExpenses: string | null,
  annualExpenses: string | null,
  includeExtra: boolean,
): HouseholdTotals {
  const monthlySalary = sumOptional(people.map((person) => person.monthlyNetBase));
  const monthlyAllowance = sumOptional(people.map((person) => person.allowanceMonthly ?? "0"));
  const monthlyNetIncome = addOptional(monthlySalary, monthlyAllowance);
  // Monthly take-home never amortizes the 13th salary or bonus. Annual inclusive
  // totals add those year-end extras on top of twelve regular months.
  const annualAllowance = monthlyAllowance === null ? null : multiplyDecimal(monthlyAllowance, "12");
  const annualGrossIncome = includeExtra
    ? sumOptional(people.map((person) => person.annualGrossBase))
    : addOptional(
        sumOptional(
          people.map((person) =>
            person.monthlyGrossBase === null ? null : multiplyDecimal(person.monthlyGrossBase, "12"),
          ),
        ),
        annualAllowance,
      );
  const annualSalary = includeExtra
    ? sumOptional(
        people.map((person) =>
          person.monthlyNetBase === null
            ? null
            : addOptional(
                multiplyDecimal(person.monthlyNetBase, String(person.salaryMonths)),
                person.annualBonusNetBase,
              ),
        ),
      )
    : sumOptional(
        people.map((person) =>
          person.monthlyNetBase === null ? null : multiplyDecimal(person.monthlyNetBase, "12"),
        ),
      );
  const annualNetIncome = addOptional(annualSalary, annualAllowance);
  const monthlySurplus =
    monthlyNetIncome === null || monthlyExpenses === null
      ? null
      : subtract(monthlyNetIncome, monthlyExpenses);
  const savingsRatePct =
    monthlySurplus === null || monthlyNetIncome === null || monthlyNetIncome === "0"
      ? null
      : multiplyDecimal(divideDecimal(monthlySurplus, monthlyNetIncome), "100");
  const annualSavings =
    annualNetIncome === null || annualExpenses === null ? null : subtract(annualNetIncome, annualExpenses);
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
  categories: CashflowCategory[],
): CategoryBreakdown[] {
  const totals = new Map<string, string | null>();
  for (const row of rows) {
    const current = totals.get(row.category) ?? "0";
    totals.set(
      row.category,
      current === null || row.monthlyBase === null ? null : addDecimal(current, row.monthlyBase),
    );
  }
  const breakdown: CategoryBreakdown[] = [];
  for (const category of categories) {
    const monthlyBase = totals.get(category.slug) ?? (category.isDefault ? null : "0");
    if (monthlyBase === null || (monthlyBase === "0" && category.isDefault)) {
      continue;
    }
    breakdown.push({
      category: category.slug,
      monthlyBase,
      sharePct: shareOf(monthlyBase, monthlyTotal),
    });
  }
  for (const [category, monthlyBase] of totals) {
    if (categories.some((item) => item.slug === category)) {
      continue;
    }
    breakdown.push({
      category,
      monthlyBase,
      sharePct: shareOf(monthlyBase, monthlyTotal),
    });
  }
  return breakdown.sort((left, right) => Number(right.monthlyBase ?? "0") - Number(left.monthlyBase ?? "0"));
}

function savingMetrics(saving: StoredSaving, baseCurrency: string): RecurringSavingView {
  const monthlyNative = monthlyEquivalent(saving.amount, saving.frequency);
  const annualNative = multiplyDecimal(monthlyNative, "12");
  const amountBase = convertToBase(saving.amount, saving.currency, baseCurrency);
  const monthlyBase = convertToBase(monthlyNative, saving.currency, baseCurrency);
  const annualBase = convertToBase(annualNative, saving.currency, baseCurrency);
  return {
    id: saving.id,
    name: saving.name,
    category: saving.category,
    amount: saving.amount,
    currency: saving.currency,
    frequency: saving.frequency,
    ownerId: saving.ownerId,
    notes: saving.notes,
    monthlyNative,
    annualNative,
    amountBase,
    monthlyBase,
    annualBase,
    missingFx: amountBase === null || monthlyBase === null || annualBase === null,
    splits: saving.splits.map((split) => {
      const splitMonthly = monthlyEquivalent(split.amount, saving.frequency);
      return {
        memberId: split.memberId,
        amount: split.amount,
        monthlyNative: splitMonthly,
        amountBase: convertToBase(split.amount, saving.currency, baseCurrency),
        monthlyBase: convertToBase(splitMonthly, saving.currency, baseCurrency),
      };
    }),
  };
}

function fillPersonBreakdown(
  people: PersonCashflow[],
  expenses: RecurringExpenseView[],
  savings: RecurringSavingView[],
  taxes: RecurringTaxView[],
  householdIncome: string | null,
): void {
  for (const person of people) {
    const expensesMonthly = sumOptional(
      expenses.filter((expense) => expense.ownerId === person.memberId).map((expense) => expense.monthlyBase),
    );
    const savingsMonthly = personAllocation(person.memberId, savings);
    const taxesMonthly = personAllocation(person.memberId, taxes);
    const income = person.totalIncomeMonthly ?? null;
    const incomeAfterTaxMonthly =
      income === null || taxesMonthly === null ? null : subtractDecimal(income, taxesMonthly);
    const freeMonthly =
      income === null || taxesMonthly === null || expensesMonthly === null || savingsMonthly === null
        ? null
        : subtractDecimal(subtractDecimal(subtractDecimal(income, taxesMonthly), expensesMonthly), savingsMonthly);
    person.incomeSharePct = shareOf(income, householdIncome);
    person.expensesMonthly = expensesMonthly;
    person.taxesMonthly = taxesMonthly;
    person.taxesRatePct = shareOf(taxesMonthly, income);
    person.expenseRatePct = shareOf(expensesMonthly, income);
    person.expenseAfterTaxPct = shareOfAfterTax(expensesMonthly, incomeAfterTaxMonthly);
    person.savingsMonthly = savingsMonthly;
    person.savingsRatePct = shareOf(savingsMonthly, income);
    person.savingsAfterTaxPct = shareOfAfterTax(savingsMonthly, incomeAfterTaxMonthly);
    person.freeMonthly = freeMonthly;
    person.freeRatePct = shareOf(freeMonthly, income);
    person.incomeAfterTaxMonthly = incomeAfterTaxMonthly;
    person.incomeAnnual = addOptional(
      income === null ? null : multiplyDecimal(income, "12"),
      person.yearEndExtraBase ?? null,
    );
    person.expensesAnnual = expensesMonthly === null ? null : multiplyDecimal(expensesMonthly, "12");
    person.taxesAnnual = taxesMonthly === null ? null : multiplyDecimal(taxesMonthly, "12");
    person.savingsAnnual = savingsMonthly === null ? null : multiplyDecimal(savingsMonthly, "12");
    person.incomeAfterTaxAnnual =
      person.incomeAnnual === null || person.taxesAnnual === null
        ? null
        : subtractDecimal(person.incomeAnnual, person.taxesAnnual);
    person.freeAnnual =
      person.incomeAnnual === null ||
      person.taxesAnnual === null ||
      person.expensesAnnual === null ||
      person.savingsAnnual === null
        ? null
        : subtractDecimal(
            subtractDecimal(subtractDecimal(person.incomeAnnual, person.taxesAnnual), person.expensesAnnual),
            person.savingsAnnual,
          );
  }
}

function fillPersonAnnualShares(people: PersonCashflow[], householdIncome: string | null): void {
  for (const person of people) {
    person.incomeShareAnnualPct = shareOf(person.incomeAnnual ?? null, householdIncome);
    person.taxesRateAnnualPct = shareOf(person.taxesAnnual ?? null, person.incomeAnnual ?? null);
    person.expenseRateAnnualPct = shareOf(person.expensesAnnual ?? null, person.incomeAnnual ?? null);
    person.expenseAfterTaxAnnualPct = shareOfAfterTax(
      person.expensesAnnual ?? null,
      person.incomeAfterTaxAnnual ?? null,
    );
    person.savingsRateAnnualPct = shareOf(person.savingsAnnual ?? null, person.incomeAnnual ?? null);
    person.savingsAfterTaxAnnualPct = shareOfAfterTax(
      person.savingsAnnual ?? null,
      person.incomeAfterTaxAnnual ?? null,
    );
    person.freeRateAnnualPct = shareOf(person.freeAnnual ?? null, person.incomeAnnual ?? null);
  }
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

function personAllocation(memberId: number, rows: RecurringSavingView[]): string | null {
  const amounts: Array<string | null> = [];
  for (const row of rows) {
    if (row.splits.length === 0) {
      if (row.ownerId === memberId) {
        amounts.push(row.monthlyBase);
      }
    } else {
      const split = row.splits.find((item) => item.memberId === memberId);
      if (split) {
        amounts.push(split.monthlyBase);
      }
    }
  }
  return amounts.length === 0 ? "0" : sumOptional(amounts);
}

function shareOf(part: string | null, whole: string | null): string | null {
  if (part === null || whole === null || whole === "0") {
    return null;
  }
  return multiplyDecimal(divideDecimal(part, whole), "100");
}

function shareOfAfterTax(part: string | null, afterTax: string | null): string | null {
  if (part === null || afterTax === null || afterTax === "0" || afterTax.startsWith("-")) {
    return null;
  }
  return multiplyDecimal(divideDecimal(part, afterTax), "100");
}

function jointSplit(
  people: PersonCashflow[],
  monthlyJointExpenses: string | null,
  includeExtra: boolean,
): JointSplit {
  const count = String(people.length);
  const equalAmount =
    people.length === 0 || monthlyJointExpenses === null ? null : divideDecimal(monthlyJointExpenses, count);
  const equalPct = people.length === 0 ? null : divideDecimal("100", count);
  const equal: SplitShare[] = people.map((person) => ({
    memberId: person.memberId,
    name: person.name,
    amount: equalAmount,
    sharePct: equalPct,
  }));
  const weights = people.map((person) =>
    includeExtra ? (person.incomeAnnual ?? person.annualNetBase) : addOptional(person.monthlyNetBase, person.allowanceMonthly ?? "0"),
  );
  const totalWeight = sumOptional(weights);
  const proportional: SplitShare[] = people.map((person, index) => {
    const weight = weights[index] ?? null;
    const sharePct =
      weight === null || totalWeight === null
        ? null
        : totalWeight === "0"
          ? equalPct
          : multiplyDecimal(divideDecimal(weight, totalWeight), "100");
    const amount =
      monthlyJointExpenses === null || sharePct === null
        ? null
        : multiplyDecimal(monthlyJointExpenses, divideDecimal(sharePct, "100"));
    return { memberId: person.memberId, name: person.name, amount, sharePct };
  });
  return { monthlyJointExpenses, equal, proportional };
}

function monthlyEquivalent(amount: string, frequency: string): string {
  if (frequency === "quarterly") {
    return divideDecimal(amount, "3");
  }
  if (frequency === "yearly") {
    return divideDecimal(amount, "12");
  }
  return amount;
}

function convertToBase(amount: string, currency: string, baseCurrency: string): string | null {
  if (amount === "0") {
    return "0";
  }
  const toChf = TO_CHF[currency];
  if (!toChf) {
    return null;
  }
  const amountChf = multiplyDecimal(amount, toChf);
  if (baseCurrency === "CHF") {
    return amountChf;
  }
  const baseToChf = TO_CHF[baseCurrency];
  if (!baseToChf) {
    return null;
  }
  return divideDecimal(amountChf, baseToChf);
}

function toIncomeView(income: StoredIncome): MemberIncomeView {
  return {
    memberId: income.memberId,
    monthlyGross: income.monthlyGross,
    monthlyNet: income.monthlyNet,
    monthlyAllowance: income.monthlyAllowance ?? "0",
    salaryMonths: income.salaryMonths,
    annualBonusGross: income.annualBonusGross,
    annualBonusNet: income.annualBonusNet,
    currency: income.currency,
    updatedAt: income.updatedAt,
  };
}

function sumOptional(values: Array<string | null>): string | null {
  let total = "0";
  for (const value of values) {
    if (value === null) {
      return null;
    }
    total = addDecimal(total, value);
  }
  return total;
}

function addOptional(left: string | null, right: string | null): string | null {
  if (left === null || right === null) {
    return null;
  }
  return addDecimal(left, right);
}

function subtract(left: string, right: string): string {
  return addDecimal(left, negate(right));
}

function negate(value: string): string {
  return value.startsWith("-") ? value.slice(1) : value === "0" ? "0" : `-${value}`;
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
