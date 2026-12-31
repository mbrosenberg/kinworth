/** Persist the adjustable pension assumptions in localStorage. */

import { defaultStorage } from "./browserStorage";
import { DEFAULT_PENSION_ASSUMPTIONS, type PensionAssumptions } from "./lib/pension";

export const PENSION_ASSUMPTIONS_STORAGE_KEY = "kinworth-pension-assumptions";

export function readPensionAssumptions(
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): PensionAssumptions {
  try {
    return mergePensionAssumptions(JSON.parse(storage?.getItem(PENSION_ASSUMPTIONS_STORAGE_KEY) ?? "{}"));
  } catch {
    return { ...DEFAULT_PENSION_ASSUMPTIONS };
  }
}

export function writePensionAssumptions(
  assumptions: PensionAssumptions,
  storage: Pick<Storage, "setItem"> | null = defaultStorage(),
): void {
  try {
    storage?.setItem(PENSION_ASSUMPTIONS_STORAGE_KEY, JSON.stringify(assumptions));
  } catch {
    // Ignore quota or private-mode failures; the in-memory values still apply.
  }
}

export function pensionAssumptionsAreDefault(assumptions: PensionAssumptions): boolean {
  return JSON.stringify(mergePensionAssumptions(assumptions)) === JSON.stringify(DEFAULT_PENSION_ASSUMPTIONS);
}

/** Keep stored values within limits in which the calculation makes sense. */
export function mergePensionAssumptions(stored: Partial<PensionAssumptions> | null): PensionAssumptions {
  const defaults = DEFAULT_PENSION_ASSUMPTIONS;
  const rate = (value: unknown, fallback: number, lowest: number, highest: number) =>
    typeof value === "number" && Number.isFinite(value) ? Math.min(highest, Math.max(lowest, value)) : fallback;
  return {
    returnRate: rate(stored?.returnRate, defaults.returnRate, -0.1, 0.2),
    inflation: rate(stored?.inflation, defaults.inflation, -0.05, 0.2),
    fundChangePerYear: rate(stored?.fundChangePerYear, defaults.fundChangePerYear, 0, 0.2),
    needShare: rate(stored?.needShare, defaults.needShare, 0, 3),
    married: typeof stored?.married === "boolean" ? stored.married : defaults.married,
  };
}
