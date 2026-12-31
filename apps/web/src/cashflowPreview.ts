/** Synthetic cash-flow math for standalone preview mode. */

import { addOptional, peoplePeriod, periodTotals, personFigures, shareOf } from "./cashflowMath";
import { addDecimal, divideDecimal, multiplyDecimal, subtractDecimal } from "./decimal";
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
  MemberIncomeView,
  PersonIncome,
  RecurringExpenseView,
  RecurringSavingView,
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
  const earners = peopleMembers.map((member) => personMetrics(member, incomes, baseCurrency));
  const expenseRows = expenses.map((expense) => expenseMetrics(expense, baseCurrency));
  const savingRows = savings.map((saving) => savingMetrics(saving, baseCurrency));
  const taxRows = taxes.map((tax) => savingMetrics(tax, baseCurrency));
  const monthlyExpenses = sumOptional(expenseRows.map((row) => row.monthlyBase));
  const annualExpenses = monthlyExpenses === null ? null : multiplyDecimal(monthlyExpenses, "12");
  const monthlySavings = sumOptional(savingRows.map((row) => row.monthlyBase));
  const monthlyTaxes = sumOptional(taxRows.map((row) => row.monthlyBase));
  const householdBase = householdTotals(earners, monthlyExpenses, annualExpenses, false);
  const householdIncl = householdTotals(earners, monthlyExpenses, annualExpenses, true);
  const expenseBreakdown = categoryBreakdown(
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
  const allowanceMonthly = sumOptional(earners.map((person) => person.allowanceMonthly ?? "0"));
  const thirteenthSalaryBase = sumOptional(earners.map((person) => person.thirteenthSalaryBase ?? "0"));
  const annualBonusBase = sumOptional(earners.map((person) => person.annualBonusNetBase ?? "0"));
  const yearEndExtraBase = addOptional(thirteenthSalaryBase, annualBonusBase);
  const incomeAnnual = addOptional(
    incomeMonthly === null ? null : multiplyDecimal(incomeMonthly, "12"),
    yearEndExtraBase,
  );
  const expensesAnnual = monthlyExpenses === null ? null : multiplyDecimal(monthlyExpenses, "12");
  const savingsAnnual = monthlySavings === null ? null : multiplyDecimal(monthlySavings, "12");
  const taxesAnnual = monthlyTaxes === null ? null : multiplyDecimal(monthlyTaxes, "12");
  const people = earners.map((person) =>
    personFigures(
      person,
      sumOptional(expenseRows.filter((row) => row.ownerId === person.memberId).map((row) => row.monthlyBase)),
      personAllocation(person.memberId, savingRows),
      personAllocation(person.memberId, taxRows),
      incomeMonthly,
      incomeAnnual,
    ),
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
    expenseCategories,
    savingCategories,
    taxCategories,
    expenseCategoryBreakdown: expenseBreakdown,
    savingCategoryBreakdown: savingBreakdown,
    taxCategoryBreakdown: taxBreakdown,
    allowanceMonthly,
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
): PersonIncome {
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
      : multiplyDecimal(divideDecimal(subtractDecimal(annualGrossBase, annualNetBase), annualGrossBase), "100");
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
  people: PersonIncome[],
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
      : subtractDecimal(monthlyNetIncome, monthlyExpenses);
  const savingsRatePct =
    monthlySurplus === null || monthlyNetIncome === null || monthlyNetIncome === "0"
      ? null
      : multiplyDecimal(divideDecimal(monthlySurplus, monthlyNetIncome), "100");
  const annualSavings =
    annualNetIncome === null || annualExpenses === null ? null : subtractDecimal(annualNetIncome, annualExpenses);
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

