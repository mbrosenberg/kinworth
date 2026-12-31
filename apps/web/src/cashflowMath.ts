/** Person and period figures shared by the person filter and the preview. */

import { addDecimal, divideDecimal, multiplyDecimal, subtractDecimal } from "./decimal";
import type { PeriodTotals, PersonCashflow, PersonIncome, PersonPeriodTotals } from "./types";

/**
 * One person's monthly and annual figures from the monthly sums. A figure is
 * null when one of its parts is unknown.
 */
export function personFigures(
  person: PersonIncome,
  monthlyExpenses: string | null,
  monthlySavings: string | null,
  monthlyTaxes: string | null,
  householdMonthlyIncome: string | null,
  householdAnnualIncome: string | null,
): PersonCashflow {
  const incomeMonthly = person.regularMonthlyIncome;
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
    person.yearEndExtraBase,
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

/** Totals and shares of one period. A figure is null when one of its parts is unknown. */
export function periodTotals(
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

/** The monthly or annual figures of each person. */
export function peoplePeriod(people: PersonCashflow[], annual: boolean): PersonPeriodTotals[] {
  return people.map((person) => ({
    memberId: person.memberId,
    name: person.name,
    income: annual ? person.incomeAnnual : person.totalIncomeMonthly,
    taxes: annual ? person.taxesAnnual : person.taxesMonthly,
    expenses: annual ? person.expensesAnnual : person.expensesMonthly,
    savings: annual ? person.savingsAnnual : person.savingsMonthly,
    free: annual ? person.freeAnnual : person.freeMonthly,
    incomeAfterTax: annual ? person.incomeAfterTaxAnnual : person.incomeAfterTaxMonthly,
    incomeSharePct: annual ? person.incomeShareAnnualPct : person.incomeSharePct,
    taxesRatePct: annual ? person.taxesRateAnnualPct : person.taxesRatePct,
    expenseRatePct: annual ? person.expenseRateAnnualPct : person.expenseRatePct,
    savingsRatePct: annual ? person.savingsRateAnnualPct : person.savingsRatePct,
    freeRatePct: annual ? person.freeRateAnnualPct : person.freeRatePct,
    expenseAfterTaxPct: annual ? person.expenseAfterTaxAnnualPct : person.expenseAfterTaxPct,
    savingsAfterTaxPct: annual ? person.savingsAfterTaxAnnualPct : person.savingsAfterTaxPct,
    thirteenthSalaryBase: person.thirteenthSalaryBase,
    annualBonusBase: person.annualBonusNetBase,
    yearEndExtraBase: person.yearEndExtraBase,
  }));
}

/** `part` as a percentage of `whole`. Null when either is unknown or `whole` is zero. */
export function shareOf(part: string | null, whole: string | null): string | null {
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

/** Sum of two amounts. Null when one is unknown. */
export function addOptional(left: string | null, right: string | null): string | null {
  if (left === null || right === null) {
    return null;
  }
  return addDecimal(left, right);
}

function isZero(value: string): boolean {
  return value === "0" || value === "-0" || /^-?0\.0+$/.test(value);
}
