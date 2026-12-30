/** Wealth projection with effective monthly compounding. All amounts are nominal CHF. */

import { finiteNonNegative } from "./mortgage";
import { pillar3aMaximum } from "./pillar3a";

export const MIN_PROJECTION_HORIZON_YEARS = 1;
export const MAX_PROJECTION_HORIZON_YEARS = 20;
export const DEFAULT_PROJECTION_HORIZON_YEARS = 5;
export const QUICK_PROJECTION_HORIZON_YEARS = [2, 3, 5, 10, 15, 20] as const;

const MIN_ANNUAL_RATE = -0.999999;

/** The four pots that grow. Property and debts are not part of the projection. */
export interface ProjectionStart {
  cash: number;
  investedFree: number;
  pillar3a: number;
  pillar2: number;
  /** People who may pay into pillar 3a. */
  pillar3aPersonCount: number;
}

export interface ProjectionAssumptions {
  pillar3aAnnual: number;
  monthlyInvestedFree: number;
  monthlyCash: number;
  annualPillar2Contribution: number;
  investedFreeReturn: number;
  pillar3aReturn: number;
  cashReturn: number;
  pillar2Return: number;
  horizonYears: number;
}

export const DEFAULT_PROJECTION_ASSUMPTIONS: ProjectionAssumptions = {
  pillar3aAnnual: 0,
  monthlyInvestedFree: 0,
  monthlyCash: 0,
  annualPillar2Contribution: 0,
  investedFreeReturn: 0.05,
  pillar3aReturn: 0.05,
  cashReturn: 0.005,
  pillar2Return: 0.02,
  horizonYears: DEFAULT_PROJECTION_HORIZON_YEARS,
};

export interface ProjectionPoint {
  month: number;
  cash: number;
  investedFree: number;
  pillar3a: number;
  pillar2: number;
  totalWealth: number;
  totalContributed: number;
  returnEffect: number;
}

export interface ProjectionResult {
  horizonYears: number;
  horizonMonths: number;
  points: ProjectionPoint[];
  pillar3aAnnualCap: number;
  pillar3aExceedsCap: boolean;
}

export function mergeProjectionAssumptions(
  partial: Partial<ProjectionAssumptions> | null | undefined,
): ProjectionAssumptions {
  const source = partial ?? {};
  const defaults = DEFAULT_PROJECTION_ASSUMPTIONS;
  return {
    pillar3aAnnual: finiteNonNegative(source.pillar3aAnnual ?? defaults.pillar3aAnnual),
    monthlyInvestedFree: finiteNonNegative(source.monthlyInvestedFree ?? defaults.monthlyInvestedFree),
    monthlyCash: finiteNonNegative(source.monthlyCash ?? defaults.monthlyCash),
    annualPillar2Contribution: finiteNonNegative(
      source.annualPillar2Contribution ?? defaults.annualPillar2Contribution,
    ),
    investedFreeReturn: clampAnnualRate(source.investedFreeReturn, defaults.investedFreeReturn),
    pillar3aReturn: clampAnnualRate(source.pillar3aReturn, defaults.pillar3aReturn),
    cashReturn: clampAnnualRate(source.cashReturn, defaults.cashReturn),
    pillar2Return: clampAnnualRate(source.pillar2Return, defaults.pillar2Return),
    horizonYears: clampHorizonYears(source.horizonYears),
  };
}

export function projectionAssumptionsAreDefault(assumptions: ProjectionAssumptions): boolean {
  const current = mergeProjectionAssumptions(assumptions);
  return (Object.keys(DEFAULT_PROJECTION_ASSUMPTIONS) as Array<keyof ProjectionAssumptions>).every(
    (key) => current[key] === DEFAULT_PROJECTION_ASSUMPTIONS[key],
  );
}

/** Keep a planning horizon on a whole year in `1..=20`. Invalid values become the default. */
export function clampHorizonYears(value: unknown): number {
  const numeric = typeof value === "number" ? value : Number(value);
  if (!Number.isFinite(numeric)) {
    return DEFAULT_PROJECTION_HORIZON_YEARS;
  }
  return Math.min(
    MAX_PROJECTION_HORIZON_YEARS,
    Math.max(MIN_PROJECTION_HORIZON_YEARS, Math.round(numeric)),
  );
}

/**
 * Chart ticks. Short horizons stay yearly. Ten to fifteen years use a two-year
 * step, and longer horizons use four years. Today and the final year are always
 * included. If the final year sits closer than one step to the previous tick,
 * that previous tick is replaced so labels stay apart.
 */
export function chartTickMonths(horizonYears: number): number[] {
  const years = clampHorizonYears(horizonYears);
  const step = years <= 9 ? 1 : years <= 15 ? 2 : 4;
  const months: number[] = [];
  for (let year = 0; year <= years; year += step) {
    months.push(year * 12);
  }
  const last = years * 12;
  if (months[months.length - 1] !== last) {
    const previousYear = months[months.length - 1] / 12;
    if (years - previousYear < step) {
      months[months.length - 1] = last;
    } else {
      months.push(last);
    }
  }
  return months;
}

/** Effective monthly rate: (1 + annual)^(1/12) − 1, never annual / 12. */
export function effectiveMonthlyRate(annualRate: number): number {
  return (1 + clampAnnualRate(annualRate, 0)) ** (1 / 12) - 1;
}

export function projectWealth(
  start: ProjectionStart,
  assumptions: Partial<ProjectionAssumptions> = {},
  asOf: Date = new Date(),
): ProjectionResult {
  const resolved = mergeProjectionAssumptions(assumptions);
  const horizonMonths = resolved.horizonYears * 12;
  const cash = finiteNonNegative(start.cash);
  const investedFree = finiteNonNegative(start.investedFree);
  const pillar3a = finiteNonNegative(start.pillar3a);
  const pillar2 = finiteNonNegative(start.pillar2);
  const monthlyPillar3a = resolved.pillar3aAnnual / 12;
  const monthlyPillar2 = resolved.annualPillar2Contribution / 12;
  const monthlyContribution =
    resolved.monthlyCash + resolved.monthlyInvestedFree + monthlyPillar3a + monthlyPillar2;
  const startTotal = cash + investedFree + pillar3a + pillar2;

  const cashPot = pot(cash, resolved.monthlyCash, resolved.cashReturn);
  const investedPot = pot(investedFree, resolved.monthlyInvestedFree, resolved.investedFreeReturn);
  const pillar3aPot = pot(pillar3a, monthlyPillar3a, resolved.pillar3aReturn);
  const pillar2Pot = pot(pillar2, monthlyPillar2, resolved.pillar2Return);

  const points: ProjectionPoint[] = [];
  for (let month = 0; month <= horizonMonths; month += 1) {
    const point = {
      cash: cashPot(month),
      investedFree: investedPot(month),
      pillar3a: pillar3aPot(month),
      pillar2: pillar2Pot(month),
    };
    const totalWealth = point.cash + point.investedFree + point.pillar3a + point.pillar2;
    const totalContributed = startTotal + month * monthlyContribution;
    points.push({ month, ...point, totalWealth, totalContributed, returnEffect: totalWealth - totalContributed });
  }

  const people = Math.max(1, Math.floor(finiteNonNegative(start.pillar3aPersonCount)));
  const pillar3aAnnualCap = pillar3aMaximum(asOf.getFullYear()) * people;
  return {
    horizonYears: resolved.horizonYears,
    horizonMonths,
    points,
    pillar3aAnnualCap,
    pillar3aExceedsCap: resolved.pillar3aAnnual - pillar3aAnnualCap > 1e-9,
  };
}

/** Value of one pot after a number of months. Contributions arrive at the end of each month. */
function pot(start: number, monthly: number, annualRate: number): (month: number) => number {
  const rate = effectiveMonthlyRate(annualRate);
  return (month) => {
    if (rate === 0) {
      return start + monthly * month;
    }
    const growth = (1 + rate) ** month;
    return start * growth + (monthly * (growth - 1)) / rate;
  };
}

function clampAnnualRate(value: number | undefined, fallback: number): number {
  if (value === undefined || !Number.isFinite(value)) {
    return fallback;
  }
  return Math.min(1, Math.max(MIN_ANNUAL_RATE, value));
}
