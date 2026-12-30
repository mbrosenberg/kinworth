/** Pull projection starting buckets from the existing dashboard and cash-flow views. */

import type { ProjectionStart } from "./lib/projection";
import { mortgagePeople, type MortgageScope } from "./mortgageInputs";
import { groupPillars, wealthTotals } from "./pillars";
import { filterDashboardForOwner } from "./portfolio";
import type { CashflowView, Dashboard } from "./types";

export type ProjectionScope = MortgageScope;

export interface ProjectionScopeInputs extends ProjectionStart {
  incompleteWealth: boolean;
}

export function projectionInputsForScope(
  dashboard: Dashboard,
  cashflow: CashflowView | null,
  scope: ProjectionScope,
): ProjectionScopeInputs {
  const scoped = scope === null ? dashboard : filterDashboardForOwner(dashboard, scope);
  const totals = wealthTotals(scoped);
  const freeGroup = groupPillars(scoped).find((group) => group.id === "free");
  const freeAssets = amountOrZero(totals.freeAssets);
  const cash = Math.min(freeAssets, amountOrZero(freeGroup?.cashTotal ?? null));
  return {
    cash,
    investedFree: freeAssets - cash,
    pillar3a: amountOrZero(totals.pillar3a),
    pillar2: amountOrZero(totals.pillar2),
    pillar3aPersonCount: scope === null ? pillar3aPeople(dashboard, cashflow) : 1,
    incompleteWealth:
      totals.freeAssets === null || totals.pillar3a === null || totals.pillar2 === null,
  };
}

/**
 * Only people with earned income may pay into pillar 3a, so children do not count.
 * Without any recorded income, every person counts.
 */
function pillar3aPeople(dashboard: Dashboard, cashflow: CashflowView | null): number {
  const earners = (cashflow?.people ?? []).filter(
    (person) => person.hasIncome && Number(person.annualGrossBase ?? 1) > 0,
  ).length;
  return earners > 0 ? earners : Math.max(1, mortgagePeople(dashboard.familyMembers).length);
}

function amountOrZero(value: string | null): number {
  if (value === null) {
    return 0;
  }
  const parsed = Number(value);
  return Number.isFinite(parsed) ? Math.max(0, parsed) : 0;
}
