/** Persist adjustable mortgage calculator assumptions in localStorage. */

import {
  DEFAULT_MORTGAGE_ASSUMPTIONS,
  mergeAssumptions,
  type MortgageAssumptions,
} from "./lib/mortgage";

export const MORTGAGE_ASSUMPTIONS_STORAGE_KEY = "kinworth-mortgage-assumptions";

export function readMortgageAssumptions(
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): MortgageAssumptions {
  if (!storage) {
    return { ...DEFAULT_MORTGAGE_ASSUMPTIONS };
  }
  try {
    const raw = storage.getItem(MORTGAGE_ASSUMPTIONS_STORAGE_KEY);
    if (!raw) {
      return { ...DEFAULT_MORTGAGE_ASSUMPTIONS };
    }
    return mergeAssumptions(JSON.parse(raw) as Partial<MortgageAssumptions>);
  } catch {
    return { ...DEFAULT_MORTGAGE_ASSUMPTIONS };
  }
}

export function writeMortgageAssumptions(
  assumptions: MortgageAssumptions,
  storage: Pick<Storage, "setItem"> | null = defaultStorage(),
): void {
  if (!storage) {
    return;
  }
  try {
    storage.setItem(MORTGAGE_ASSUMPTIONS_STORAGE_KEY, JSON.stringify(assumptions));
  } catch {
    // Ignore quota or private-mode failures; the in-memory values still apply.
  }
}

export function assumptionsAreDefault(assumptions: MortgageAssumptions): boolean {
  return (
    assumptions.includePillar3a === DEFAULT_MORTGAGE_ASSUMPTIONS.includePillar3a &&
    assumptions.includePillar2 === DEFAULT_MORTGAGE_ASSUMPTIONS.includePillar2 &&
    assumptions.pillar2Mode === DEFAULT_MORTGAGE_ASSUMPTIONS.pillar2Mode &&
    assumptions.sideCostRate === DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate &&
    assumptions.liquidityReserve === DEFAULT_MORTGAGE_ASSUMPTIONS.liquidityReserve &&
    assumptions.withdrawalTaxRate === DEFAULT_MORTGAGE_ASSUMPTIONS.withdrawalTaxRate &&
    assumptions.marketInterestRate === DEFAULT_MORTGAGE_ASSUMPTIONS.marketInterestRate &&
    assumptions.calculatoryInterestRate === DEFAULT_MORTGAGE_ASSUMPTIONS.calculatoryInterestRate &&
    assumptions.maintenanceRate === DEFAULT_MORTGAGE_ASSUMPTIONS.maintenanceRate &&
    assumptions.amortizationYears === DEFAULT_MORTGAGE_ASSUMPTIONS.amortizationYears &&
    assumptions.firstMortgageCeiling === DEFAULT_MORTGAGE_ASSUMPTIONS.firstMortgageCeiling
  );
}

function defaultStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
