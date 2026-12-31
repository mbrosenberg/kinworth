/** When a saving goal is reached. No return is assumed: a goal is money for a date. */

import { monthsBetween } from "./months";

/** Rounding noise that must not add a month or a franc. */
const EPSILON = 1e-6;

export interface GoalPlan {
  target: number;
  saved: number;
  monthly: number;
  /** Month in which the money is needed, as `2028-12`. */
  dueMonth: string | null;
}

export interface GoalOutlook {
  /** Between 0 and 1. */
  progress: number;
  /** Months until the target is saved, or `null` when nothing is put aside. */
  monthsLeft: number | null;
  /** Months after the wished date, `0` in time, or `null` without a date or without an end. */
  monthsLate: number | null;
  /** True when the money is not there at the wished date. */
  late: boolean;
  /** Amount per month that reaches the target in time, or `null` without a date that is still ahead. */
  neededMonthly: number | null;
}

export function goalOutlook(goal: GoalPlan, today: string): GoalOutlook {
  const missing = Math.max(0, goal.target - goal.saved);
  const monthsLeft =
    missing === 0 ? 0 : goal.monthly > 0 ? Math.ceil(missing / goal.monthly - EPSILON) : null;
  const monthsToDue = goal.dueMonth === null ? null : monthsBetween(today, goal.dueMonth);
  return {
    progress: goal.target > 0 ? Math.min(1, Math.max(0, goal.saved / goal.target)) : 0,
    monthsLeft,
    monthsLate: monthsToDue === null || monthsLeft === null ? null : Math.max(0, monthsLeft - Math.max(0, monthsToDue)),
    late: monthsToDue !== null && missing > 0 && (monthsLeft === null || monthsLeft > Math.max(0, monthsToDue)),
    neededMonthly:
      monthsToDue === null || monthsToDue <= 0 || missing === 0 ? null : Math.ceil(missing / monthsToDue - EPSILON),
  };
}
