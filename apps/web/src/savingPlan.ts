/** What a household adds to its wealth each month, from the plan it already recorded. */

import type { MortgageScope } from "./mortgageInputs";
import { filterDashboardForOwner } from "./portfolio";
import type { CashflowView, Dashboard, RecurringSavingView } from "./types";

const PILLAR_3A_CATEGORY = "pillar_3a";
const PILLAR_2_CATEGORY = "pillar_2";

export interface MonthlySaving {
  freeWealth: number;
  pillar3a: number;
  pillar2: number;
  /** At least one saving has no exchange rate and is not counted. */
  incomplete: boolean;
}

/**
 * Planned savings by pot. The pension fund grows by the difference between the
 * two latest certificates of each account, which holds the contributions, the
 * interest, and any purchase. Without two certificates, only planned savings
 * for pillar 2 count.
 */
export function monthlySavingForScope(
  dashboard: Dashboard,
  cashflow: CashflowView | null,
  scope: MortgageScope,
): MonthlySaving {
  const saving: MonthlySaving = { freeWealth: 0, pillar3a: 0, pillar2: 0, incomplete: false };
  for (const entry of cashflow?.savings ?? []) {
    const amount = savingAmount(entry, scope);
    if (amount === null) {
      saving.incomplete = true;
    } else if (entry.category === PILLAR_3A_CATEGORY) {
      saving.pillar3a += amount;
    } else if (entry.category === PILLAR_2_CATEGORY) {
      saving.pillar2 += amount;
    } else {
      saving.freeWealth += amount;
    }
  }
  const certified = certifiedPensionGrowth(dashboard, scope);
  return certified === null ? saving : { ...saving, pillar2: certified };
}

/** Monthly amount in the base currency, `0` for an entry of someone else, or `null` when it is unknown. */
function savingAmount(entry: RecurringSavingView, scope: MortgageScope): number | null {
  if (scope === null) {
    return entry.monthlyBase === null ? null : Number(entry.monthlyBase);
  }
  if (entry.splits.length === 0) {
    if (entry.ownerId !== scope) {
      return 0;
    }
    return entry.monthlyBase === null ? null : Number(entry.monthlyBase);
  }
  const split = entry.splits.find((item) => item.memberId === scope);
  if (!split) {
    return 0;
  }
  return split.monthlyBase === null ? null : Number(split.monthlyBase);
}

function certifiedPensionGrowth(dashboard: Dashboard, scope: MortgageScope): number | null {
  const { accounts } = scope === null ? dashboard : filterDashboardForOwner(dashboard, scope);
  let growth: number | null = null;
  for (const account of accounts) {
    const [latest, previous] = [...(account.pillar2Entries ?? [])].sort((left, right) => right.year - left.year);
    if (latest && previous) {
      const months = (latest.year - previous.year) * 12;
      growth = (growth ?? 0) + (Number(latest.valueChf) - Number(previous.valueChf)) / months;
    }
  }
  return growth === null ? null : Math.max(0, growth);
}
