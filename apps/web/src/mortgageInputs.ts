/** Pull mortgage calculator inputs from the existing dashboard and cash-flow views. */

import { wealthTotals } from "./pillars";
import { filterDashboardForOwner } from "./portfolio";
import type { CashflowView, Dashboard, FamilyMember } from "./types";
import type { MortgageInputs } from "./lib/mortgage";

export type MortgageScope = number | null;

export interface MortgageScopeInputs extends MortgageInputs {
  incompleteWealth: boolean;
  missingIncome: boolean;
}

export function mortgagePeople(members: FamilyMember[]): FamilyMember[] {
  return [...members]
    .filter((member) => member.kind !== "joint")
    .sort((left, right) => left.sortOrder - right.sortOrder);
}

export function mortgageInputsForScope(
  dashboard: Dashboard,
  cashflow: CashflowView | null,
  scope: MortgageScope,
): MortgageScopeInputs {
  const scoped = scope === null ? dashboard : filterDashboardForOwner(dashboard, scope);
  const totals = wealthTotals(scoped);
  const freeWealth = amountOrZero(totals.freeAssets);
  const pillar3a = amountOrZero(totals.pillar3a);
  const pillar2 = amountOrZero(totals.pillar2);
  const income = grossIncomeForScope(cashflow, scope);
  return {
    freeWealth,
    pillar3a,
    pillar2,
    grossAnnualIncome: income.value,
    incompleteWealth:
      totals.freeAssets === null || totals.pillar3a === null || totals.pillar2 === null,
    missingIncome: income.missing,
  };
}

export function grossIncomeForScope(
  cashflow: CashflowView | null,
  scope: MortgageScope,
): { value: number; missing: boolean } {
  if (cashflow === null) {
    return { value: 0, missing: true };
  }
  const people =
    scope === null ? cashflow.people : cashflow.people.filter((person) => person.memberId === scope);
  if (people.length === 0) {
    return { value: 0, missing: true };
  }
  if (people.some((person) => person.annualGrossBase === null)) {
    return { value: 0, missing: true };
  }
  const value = people.reduce((sum, person) => sum + Number(person.annualGrossBase), 0);
  return { value: Number.isFinite(value) ? Math.max(0, value) : 0, missing: false };
}

export function amountOrZero(value: string | null): number {
  if (value === null) {
    return 0;
  }
  const parsed = Number(value);
  return Number.isFinite(parsed) ? Math.max(0, parsed) : 0;
}
