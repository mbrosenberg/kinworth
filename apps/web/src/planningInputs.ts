/** Figures of the goals and pension page, read from wealth, cash flow, and the entered plan. */

import { accountValue } from "./components/hubFormat";
import { goalOutlook, type GoalOutlook } from "./lib/savingGoal";
import type { PensionPerson, PensionWealth } from "./lib/pension";
import { mortgageInputsForScope, type MortgageScope } from "./mortgageInputs";
import { filterDashboardForOwner } from "./portfolio";
import { monthlySavingForScope } from "./savingPlan";
import type { CashflowView, Dashboard, PensionPlan, PlanningView, SavingGoal } from "./types";

export interface GoalFigures extends GoalOutlook {
  goal: SavingGoal;
  target: number;
  saved: number;
  monthly: number;
  /** The linked account has no value in CHF. */
  unknownBalance: boolean;
}

export function goalsForScope(
  dashboard: Dashboard,
  planning: PlanningView,
  scope: MortgageScope,
  today: string,
): GoalFigures[] {
  return planning.goals
    .filter((goal) => scope === null || goal.ownerId === scope)
    .map((goal) => {
      const account = dashboard.accounts.find((item) => item.key === goal.accountKey);
      const balance = account ? accountValue(account) : goal.savedChf;
      const plan = {
        target: Number(goal.targetChf),
        saved: Math.max(0, Number(balance ?? 0)),
        monthly: Number(goal.monthlyChf),
        dueMonth: goal.dueMonth,
      };
      return { ...goalOutlook(plan, today), ...plan, goal, unknownBalance: balance === null };
    });
}

export interface PensionInputs {
  people: PensionPerson[];
  wealth: PensionWealth;
  /** Today's spending per month: planned expenses and taxes. `null` without any. */
  spending: number | null;
  /** People whose birth year is known but not every pension. */
  withoutPension: PensionPlan[];
  /** Part of the wealth or of the savings has no value in CHF. */
  incomplete: boolean;
}

export function pensionInputsForScope(
  dashboard: Dashboard,
  cashflow: CashflowView | null,
  planning: PlanningView,
  goals: GoalFigures[],
  scope: MortgageScope,
): PensionInputs {
  const plans = plansForScope(planning, scope).filter((plan) => plan.birthYear !== null);
  const wealth = mortgageInputsForScope(dashboard, cashflow, scope);
  const saving = monthlySavingForScope(dashboard, cashflow, scope);
  const forGoals = goals.reduce((sum, goal) => sum + goal.saved, 0);
  return {
    people: plans.map((plan) => ({
      birthYear: plan.birthYear ?? 0,
      ahvMonthly: amount(plan.ahvMonthlyChf),
      fundMonthly: amount(plan.fundMonthlyChf),
    })),
    wealth: {
      start: Math.max(0, wealth.freeWealth + wealth.pillar3a - forGoals),
      monthly: saving.freeWealth + saving.pillar3a,
      goals: goals
        .filter((goal) => goal.monthsLeft !== null)
        .map((goal) => ({ monthly: goal.monthly, months: goal.monthsLeft ?? 0 })),
    },
    spending: spendingForScope(cashflow, scope),
    withoutPension: plans.filter((plan) => plan.ahvMonthlyChf === null || plan.fundMonthlyChf === null),
    incomplete: wealth.incompleteWealth || saving.incomplete,
  };
}

export function plansForScope(planning: PlanningView, scope: MortgageScope): PensionPlan[] {
  return planning.people.filter((plan) => scope === null || plan.memberId === scope);
}

/** What is left of the income each month after spending and saving, or `null` when it is unknown. */
export function freePerMonth(cashflow: CashflowView | null, scope: MortgageScope): number | null {
  const totals = periodForScope(cashflow, scope);
  return totals && Number(totals.income ?? 0) > 0 ? amount(totals.free) : null;
}

/** Accounts for pillar 3a. Each one is drawn as a whole, so several can be drawn in several years. */
export function pillar3aAccounts(dashboard: Dashboard, scope: MortgageScope): number {
  const { accounts } = scope === null ? dashboard : filterDashboardForOwner(dashboard, scope);
  return accounts.filter((account) => account.category === "pillar3a").length;
}

function spendingForScope(cashflow: CashflowView | null, scope: MortgageScope): number | null {
  const totals = periodForScope(cashflow, scope);
  if (!totals || totals.expenses === null || totals.taxes === null) {
    return null;
  }
  const spending = Number(totals.expenses) + Number(totals.taxes);
  return spending > 0 ? spending : null;
}

function periodForScope(cashflow: CashflowView | null, scope: MortgageScope) {
  return scope === null
    ? cashflow?.householdMonthly
    : cashflow?.peopleMonthly.find((person) => person.memberId === scope);
}

function amount(value: string | null): number | null {
  return value === null ? null : Number(value);
}
