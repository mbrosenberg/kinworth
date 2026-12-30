/** Persist the savings plan and return assumptions in localStorage, one set per person view. */

import type { MortgageScope } from "./mortgageInputs";
import {
  DEFAULT_PROJECTION_ASSUMPTIONS,
  mergeProjectionAssumptions,
  projectionAssumptionsAreDefault,
  type ProjectionAssumptions,
} from "./lib/projection";

export const PROJECTION_ASSUMPTIONS_STORAGE_KEY = "kinworth-projection-assumptions";

export interface ProjectionHorizonState {
  horizonYears: number;
  persisted: boolean;
}

export type LoadProjectionHorizon = () => Promise<ProjectionHorizonState>;
export type SaveProjectionHorizon = (horizonYears: number) => Promise<void>;

export { projectionAssumptionsAreDefault };

export function projectionAssumptionsKey(scope: MortgageScope): string {
  return `${PROJECTION_ASSUMPTIONS_STORAGE_KEY}:${scope ?? "all"}`;
}

export function readProjectionAssumptions(
  scope: MortgageScope,
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): ProjectionAssumptions {
  if (!storage) {
    return { ...DEFAULT_PROJECTION_ASSUMPTIONS };
  }
  try {
    const raw = storage.getItem(projectionAssumptionsKey(scope));
    if (!raw) {
      return { ...DEFAULT_PROJECTION_ASSUMPTIONS };
    }
    return mergeProjectionAssumptions(JSON.parse(raw) as Partial<ProjectionAssumptions>);
  } catch {
    return { ...DEFAULT_PROJECTION_ASSUMPTIONS };
  }
}

export function writeProjectionAssumptions(
  scope: MortgageScope,
  assumptions: ProjectionAssumptions,
  storage: Pick<Storage, "setItem"> | null = defaultStorage(),
): void {
  if (!storage) {
    return;
  }
  try {
    storage.setItem(projectionAssumptionsKey(scope), JSON.stringify(mergeProjectionAssumptions(assumptions)));
  } catch {
    // Ignore quota or private-mode failures; the in-memory values still apply.
  }
}

function defaultStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
