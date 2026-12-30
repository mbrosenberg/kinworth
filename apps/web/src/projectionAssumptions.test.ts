import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { DEFAULT_PROJECTION_ASSUMPTIONS } from "./lib/projection";
import {
  projectionAssumptionsAreDefault,
  projectionAssumptionsKey,
  readOwnHorizon,
  readProjectionAssumptions,
  writeOwnHorizon,
  writeProjectionAssumptions,
} from "./projectionAssumptions";

describe("projection assumptions storage", () => {
  it("returns defaults when nothing is stored", () => {
    const storage = memoryStorage();
    assert.deepEqual(readProjectionAssumptions(null, storage), DEFAULT_PROJECTION_ASSUMPTIONS);
  });

  it("round-trips edited assumptions and detects a resettable change", () => {
    const storage = memoryStorage();
    const edited = { ...DEFAULT_PROJECTION_ASSUMPTIONS, investedFreeReturn: 0.06, monthlyCash: 250 };
    writeProjectionAssumptions(null, edited, storage);
    assert.equal(storage.getItem(projectionAssumptionsKey(null))?.includes("0.06"), true);
    assert.equal(readProjectionAssumptions(null, storage).investedFreeReturn, 0.06);
    assert.equal(readProjectionAssumptions(null, storage).monthlyCash, 250);
    assert.equal(projectionAssumptionsAreDefault(edited), false);
    assert.equal(projectionAssumptionsAreDefault(DEFAULT_PROJECTION_ASSUMPTIONS), true);
  });

  it("falls back to defaults when stored JSON is unreadable", () => {
    const storage = memoryStorage();
    storage.setItem(projectionAssumptionsKey(null), "{not-json");
    assert.deepEqual(readProjectionAssumptions(null, storage), DEFAULT_PROJECTION_ASSUMPTIONS);
  });

  it("fills omitted fields from defaults", () => {
    const storage = memoryStorage();
    storage.setItem(projectionAssumptionsKey(null), JSON.stringify({ monthlyCash: 100 }));
    const loaded = readProjectionAssumptions(null, storage);
    assert.equal(loaded.monthlyCash, 100);
    assert.equal(loaded.investedFreeReturn, DEFAULT_PROJECTION_ASSUMPTIONS.investedFreeReturn);
    assert.equal(loaded.horizonYears, DEFAULT_PROJECTION_ASSUMPTIONS.horizonYears);
  });

  it("keeps one savings plan per person view", () => {
    const storage = memoryStorage();
    writeProjectionAssumptions(1, { ...DEFAULT_PROJECTION_ASSUMPTIONS, monthlyCash: 250 }, storage);
    assert.equal(readProjectionAssumptions(1, storage).monthlyCash, 250);
    assert.equal(readProjectionAssumptions(2, storage).monthlyCash, 0);
    assert.equal(readProjectionAssumptions(null, storage).monthlyCash, 0);
  });

  it("preserves a stored ten-year horizon and clamps values outside one through twenty", () => {
    const storage = memoryStorage();
    storage.setItem(projectionAssumptionsKey(null), JSON.stringify({ horizonYears: 10 }));
    assert.equal(readProjectionAssumptions(null, storage).horizonYears, 10);
    storage.setItem(projectionAssumptionsKey(null), JSON.stringify({ horizonYears: 20 }));
    assert.equal(readProjectionAssumptions(null, storage).horizonYears, 20);
    storage.setItem(projectionAssumptionsKey(null), JSON.stringify({ horizonYears: 25 }));
    assert.equal(readProjectionAssumptions(null, storage).horizonYears, 20);
  });

  it("keeps the horizon of someone who may only read, and ignores a broken one", () => {
    const storage = memoryStorage();
    assert.equal(readOwnHorizon(storage), null);
    writeOwnHorizon(12, storage);
    assert.deepEqual(readOwnHorizon(storage), { horizonYears: 12, persisted: true });
    const broken = { getItem: () => "soon" };
    assert.equal(readOwnHorizon(broken), null);
    assert.equal(readOwnHorizon(null), null);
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
