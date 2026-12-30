/** Remember the purchase price a person typed into the mortgage check, one per person view. */

import type { MortgageScope } from "./mortgageInputs";

export const MORTGAGE_DESIRED_PRICE_STORAGE_KEY = "kinworth-mortgage-desired-price";

export function desiredPriceKey(scope: MortgageScope): string {
  return `${MORTGAGE_DESIRED_PRICE_STORAGE_KEY}:${scope ?? "all"}`;
}

/** The typed price, or `null` when the check follows the maximum price. */
export function readDesiredPurchasePrice(
  scope: MortgageScope,
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): number | null {
  try {
    const raw = storage?.getItem(desiredPriceKey(scope));
    if (!raw) {
      return null;
    }
    const parsed = Number(raw);
    return Number.isFinite(parsed) && parsed >= 0 ? parsed : null;
  } catch {
    return null;
  }
}

export function writeDesiredPurchasePrice(
  scope: MortgageScope,
  price: number | null,
  storage: Pick<Storage, "setItem" | "removeItem"> | null = defaultStorage(),
): void {
  try {
    if (price === null) {
      storage?.removeItem(desiredPriceKey(scope));
    } else {
      storage?.setItem(desiredPriceKey(scope), String(Math.max(0, price)));
    }
  } catch {
    // Ignore quota or private-mode failures; the in-memory value still applies.
  }
}

function defaultStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}
