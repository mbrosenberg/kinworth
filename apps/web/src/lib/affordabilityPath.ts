/** How the affordable purchase price grows while a household keeps saving. */

import { calculateMortgage, type MortgageAssumptions, type MortgageInputs, type MortgageScenario } from "./mortgage";

/** Search limit for the month in which a price becomes possible. */
export const MAX_AFFORDABLE_YEARS = 30;

export interface MonthlyGrowth {
  freeWealth: number;
  pillar3a: number;
  pillar2: number;
}

export interface AffordabilityPoint {
  month: number;
  maxPrice: number;
  /** Own money that counts for the purchase, after taxes and the reserve. */
  equity: number;
}

/** The inputs after some months of saving, with the same income and without any return. */
export function inputsAfterMonths(inputs: MortgageInputs, growth: MonthlyGrowth, month: number): MortgageInputs {
  return {
    ...inputs,
    freeWealth: inputs.freeWealth + growth.freeWealth * month,
    pillar3a: inputs.pillar3a + growth.pillar3a * month,
    pillar2: inputs.pillar2 + growth.pillar2 * month,
  };
}

export function affordabilityPath(
  inputs: MortgageInputs,
  assumptions: MortgageAssumptions,
  growth: MonthlyGrowth,
  months: number,
): AffordabilityPoint[] {
  return Array.from({ length: months + 1 }, (_, month) => {
    const result = calculateMortgage(inputsAfterMonths(inputs, growth, month), assumptions);
    return { month, maxPrice: result.maxLtv.maxPurchasePrice, equity: result.totalEquity };
  });
}

/** Months until a price is possible, `0` for today, or `null` when saving alone does not get there in time. */
export function monthsUntilAffordable(
  inputs: MortgageInputs,
  assumptions: MortgageAssumptions,
  growth: MonthlyGrowth,
  price: number,
): number | null {
  for (let month = 0; month <= MAX_AFFORDABLE_YEARS * 12; month += 1) {
    const { maxLtv } = calculateMortgage(inputsAfterMonths(inputs, growth, month), assumptions);
    // Prices are rounded to whole francs on screen.
    if (maxLtv.maxPurchasePrice + 0.5 >= price) {
      return month;
    }
  }
  return null;
}

/** Free assets and pension money that are still there once a price and its costs are paid. */
export function wealthAfterPurchase(
  inputs: MortgageInputs,
  assumptions: MortgageAssumptions,
  scenario: MortgageScenario,
): number {
  const { inputs: funds, taxPillar3a, taxPillar2, totalEquity } = calculateMortgage(inputs, assumptions);
  const spent = Math.min(totalEquity, scenario.equityInProperty + scenario.sideCosts);
  return Math.max(0, funds.freeWealth + funds.pillar3a + funds.pillar2 - taxPillar3a - taxPillar2 - spent);
}
