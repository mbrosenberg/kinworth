import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { DEFAULT_MORTGAGE_ASSUMPTIONS } from "./lib/mortgage";
import {
  assumptionsAreDefault,
  MORTGAGE_ASSUMPTIONS_STORAGE_KEY,
  readMortgageAssumptions,
  writeMortgageAssumptions,
} from "./mortgageAssumptions";

describe("mortgage assumptions storage", () => {
  it("returns Swiss defaults when nothing is stored", () => {
    const storage = memoryStorage();
    assert.deepEqual(readMortgageAssumptions(storage), DEFAULT_MORTGAGE_ASSUMPTIONS);
    assert.equal(readMortgageAssumptions(storage).liquidityReserve, 0);
  });

  it("falls back to a zero liquidity reserve when the stored payload omits it", () => {
    const storage = memoryStorage();
    const withoutReserve: Partial<typeof DEFAULT_MORTGAGE_ASSUMPTIONS> = {
      ...DEFAULT_MORTGAGE_ASSUMPTIONS,
    };
    delete withoutReserve.liquidityReserve;
    storage.setItem(MORTGAGE_ASSUMPTIONS_STORAGE_KEY, JSON.stringify(withoutReserve));
    assert.equal(readMortgageAssumptions(storage).liquidityReserve, 0);
    assert.equal(assumptionsAreDefault(readMortgageAssumptions(storage)), true);
  });

  it("keeps a manually stored non-zero liquidity reserve", () => {
    const storage = memoryStorage();
    const edited = { ...DEFAULT_MORTGAGE_ASSUMPTIONS, liquidityReserve: 10_000 };
    writeMortgageAssumptions(edited, storage);
    assert.equal(readMortgageAssumptions(storage).liquidityReserve, 10_000);
    assert.equal(assumptionsAreDefault(edited), false);
  });

  it("round-trips edited assumptions and detects a resettable change", () => {
    const storage = memoryStorage();
    const edited = { ...DEFAULT_MORTGAGE_ASSUMPTIONS, marketInterestRate: 0.02, includePillar3a: false };
    writeMortgageAssumptions(edited, storage);
    assert.equal(storage.getItem(MORTGAGE_ASSUMPTIONS_STORAGE_KEY)?.includes("0.02"), true);
    assert.equal(readMortgageAssumptions(storage).marketInterestRate, 0.02);
    assert.equal(readMortgageAssumptions(storage).includePillar3a, false);
    assert.equal(assumptionsAreDefault(edited), false);
    assert.equal(assumptionsAreDefault(DEFAULT_MORTGAGE_ASSUMPTIONS), true);
  });

  it("falls back to defaults when stored JSON is unreadable", () => {
    const storage = memoryStorage();
    storage.setItem(MORTGAGE_ASSUMPTIONS_STORAGE_KEY, "{not-json");
    assert.deepEqual(readMortgageAssumptions(storage), DEFAULT_MORTGAGE_ASSUMPTIONS);
  });
});

function memoryStorage(): Pick<Storage, "getItem" | "setItem"> & { getItem(key: string): string | null } {
  const data = new Map<string, string>();
  return {
    getItem(key: string) {
      return data.get(key) ?? null;
    },
    setItem(key: string, value: string) {
      data.set(key, value);
    },
  };
}
