import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { affordabilityPath, monthsUntilAffordable, wealthAfterPurchase } from "./lib/affordabilityPath";
import { calculateMortgage, DEFAULT_MORTGAGE_ASSUMPTIONS, evaluatePurchasePrice } from "./lib/mortgage";

const inputs = { freeWealth: 200_000, pillar3a: 50_000, pillar2: 100_000, grossAnnualIncome: 180_000 };
const growth = { freeWealth: 2_000, pillar3a: 600, pillar2: 1_000 };
const assumptions = { ...DEFAULT_MORTGAGE_ASSUMPTIONS, includePillar2: false, liquidityReserve: 30_000 };

describe("affordable price over time", () => {
  it("starts with the price of today and never falls while money is saved", () => {
    const path = affordabilityPath(inputs, assumptions, growth, 60);
    assert.equal(path.length, 61);
    assert.equal(path[0].maxPrice, calculateMortgage(inputs, assumptions).maxLtv.maxPurchasePrice);
    for (let month = 1; month < path.length; month += 1) {
      assert.ok(path[month].maxPrice > path[month - 1].maxPrice);
    }
  });

  it("finds the first month in which a price fits", () => {
    const path = affordabilityPath(inputs, assumptions, growth, 60);
    const price = path[24].maxPrice;
    assert.equal(monthsUntilAffordable(inputs, assumptions, growth, price), 24);
    assert.equal(monthsUntilAffordable(inputs, assumptions, growth, path[0].maxPrice), 0);
  });

  it("gives up when saving does not get there", () => {
    const none = { freeWealth: 0, pillar3a: 0, pillar2: 0 };
    assert.equal(monthsUntilAffordable(inputs, assumptions, none, 5_000_000), null);
  });

  it("keeps the reserve and the pension fund that is not used", () => {
    const { maxLtv } = calculateMortgage(inputs, assumptions);
    assert.ok(Math.abs(wealthAfterPurchase(inputs, assumptions, maxLtv) - 130_000) < 1e-6);
  });

  it("adds up what is spent, the tax, and what is left", () => {
    const cheap = evaluatePurchasePrice(inputs, assumptions, 100_000);
    // 350'000 in total, less 2'500 tax on pillar 3a, 100'000 for the price, and 2'500 purchase costs.
    assert.ok(Math.abs(wealthAfterPurchase(inputs, assumptions, cheap) - 245_000) < 1e-6);
  });
});
