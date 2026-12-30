import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  calculatoryAnnualCost,
  calculateMortgage,
  DEFAULT_MORTGAGE_ASSUMPTIONS,
  evaluatePurchasePrice,
  type MortgageAssumptions,
  type MortgageInputs,
} from "./lib/mortgage";

const SAMPLE: MortgageInputs = {
  freeWealth: 220_000,
  pillar3a: 45_000,
  pillar2: 90_000,
  grossAnnualIncome: 160_000,
};

function close(actual: number, expected: number, digits = 6): void {
  assert.ok(
    Math.abs(actual - expected) <= 10 ** -digits,
    `expected ${actual} to be close to ${expected}`,
  );
}

function bruteForceMaxPrice(
  inputs: MortgageInputs,
  assumptions: MortgageAssumptions,
  allowSecondMortgage: boolean,
): number {
  const result = calculateMortgage(inputs, assumptions);
  const equityCap = allowSecondMortgage
    ? equityCapMaxLtv(result.hardEquity, result.totalEquity, inputs, assumptions)
    : Math.min(
        result.hardEquity / (0.1 + assumptions.sideCostRate),
        result.totalEquity / (1 - assumptions.firstMortgageCeiling + assumptions.sideCostRate),
      );
  if (inputs.grossAnnualIncome <= 0 || equityCap <= 0) {
    return 0;
  }
  const budget = inputs.grossAnnualIncome / 3;
  let low = 0;
  let high = equityCap;
  for (let i = 0; i < 80; i += 1) {
    const mid = (low + high) / 2;
    const cost = calculatoryAnnualCost(mid, result.totalEquity, assumptions, { allowSecondMortgage });
    if (cost <= budget + 1e-8) {
      low = mid;
    } else {
      high = mid;
    }
  }
  return low;
}

function equityCapMaxLtv(
  hardEquity: number,
  totalEquity: number,
  inputs: MortgageInputs,
  assumptions: MortgageAssumptions,
): number {
  const k = assumptions.sideCostRate;
  const pHard = hardEquity / (0.1 + k);
  if (assumptions.includePillar2 && assumptions.pillar2Mode === "pledge") {
    return Math.min((hardEquity + inputs.pillar2) / (0.2 + k), pHard);
  }
  return Math.min(pHard, totalEquity / (0.2 + k));
}

describe("swiss mortgage engine", () => {
  it("uses the documented Swiss defaults", () => {
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.includePillar3a, true);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.includePillar2, true);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.pillar2Mode, "withdrawal");
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate, 0.025);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.liquidityReserve, 0);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.withdrawalTaxRate, 0.05);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.marketInterestRate, 0.016);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.calculatoryInterestRate, 0.05);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.maintenanceRate, 0.01);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.amortizationYears, 15);
    assert.equal(DEFAULT_MORTGAGE_ASSUMPTIONS.firstMortgageCeiling, 0.65);
  });

  it("limits the purchase by affordability when income is the tight constraint", () => {
    const result = calculateMortgage(SAMPLE);
    assert.equal(result.maxLtv.limitingFactor, "affordability");
    assert.ok(result.maxLtv.maxPurchasePrice > 0);
    const budget = SAMPLE.grossAnnualIncome / 3;
    const cost = calculatoryAnnualCost(
      result.maxLtv.maxPurchasePrice,
      result.totalEquity,
      result.assumptions,
      { allowSecondMortgage: true },
    );
    close(cost, budget, 4);
    assert.ok(result.maxLtv.affordabilityRatio <= 1 / 3 + 1e-9);
  });

  it("limits the purchase by total equity when income is abundant", () => {
    const result = calculateMortgage({ ...SAMPLE, grossAnnualIncome: 2_000_000 });
    assert.equal(result.maxLtv.limitingFactor, "equity");
    const expected = result.totalEquity / (0.2 + DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate);
    close(result.maxLtv.maxPurchasePrice, expected, 6);
    close(result.maxLtv.ltv, result.maxLtv.mortgageTotal / result.maxLtv.maxPurchasePrice, 9);
    assert.ok(result.maxLtv.ltv <= 0.8 + 1e-9);
  });

  it("limits the purchase by hard equity in pledge mode with a large pension balance", () => {
    const result = calculateMortgage(
      { freeWealth: 40_000, pillar3a: 10_000, pillar2: 400_000, grossAnnualIncome: 2_000_000 },
      { pillar2Mode: "pledge" },
    );
    assert.equal(result.maxLtv.limitingFactor, "hard_equity");
    const expected = result.hardEquity / (0.1 + DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate);
    close(result.maxLtv.maxPurchasePrice, expected, 6);
    assert.ok(result.maxLtv.ltv <= 0.9 + 1e-9);
    assert.ok(result.maxLtv.pledgedPillar2Used >= 0);
  });

  it("stays in a first-mortgage-only structure when equity covers more than 35 percent", () => {
    const result = calculateMortgage({
      freeWealth: 900_000,
      pillar3a: 0,
      pillar2: 0,
      grossAnnualIncome: 180_000,
    });
    assert.equal(result.maxLtv.secondMortgage, 0);
    assert.equal(result.maxLtv.annualAmortization, 0);
    assert.ok(result.maxLtv.ltv <= 0.65 + 1e-9);
    close(result.maxLtv.maxPurchasePrice, result.firstOnly.maxPurchasePrice, 4);
  });

  it("treats withdrawn pillar 2 as equity and pledged pillar 2 as collateral only", () => {
    const withdrawal = calculateMortgage(SAMPLE, { pillar2Mode: "withdrawal" });
    const pledge = calculateMortgage(SAMPLE, { pillar2Mode: "pledge" });
    assert.ok(withdrawal.totalEquity > pledge.totalEquity);
    close(pledge.totalEquity, pledge.hardEquity, 9);
    assert.equal(withdrawal.taxPillar2 > 0, true);
    assert.equal(pledge.taxPillar2, 0);
    assert.ok(withdrawal.maxLtv.maxPurchasePrice !== pledge.maxLtv.maxPurchasePrice);
    assert.equal(pledge.maxLtv.withdrawnPillar2, 0);
  });

  it("caps pledged financing by collateral and by affordability", () => {
    const collateral = calculateMortgage(
      { freeWealth: 80_000, pillar3a: 0, pillar2: 20_000, grossAnnualIncome: 2_000_000 },
      { pillar2Mode: "pledge", includePillar3a: false },
    );
    const expected = Math.min(
      (collateral.hardEquity + 20_000) / (0.2 + DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate),
      collateral.hardEquity / (0.1 + DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate),
    );
    close(collateral.maxLtv.maxPurchasePrice, expected, 6);

    const affordability = calculateMortgage(
      { freeWealth: 80_000, pillar3a: 0, pillar2: 20_000, grossAnnualIncome: 40_000 },
      { pillar2Mode: "pledge", includePillar3a: false },
    );
    assert.equal(affordability.maxLtv.limitingFactor, "affordability");
    const budget = 40_000 / 3;
    close(
      calculatoryAnnualCost(affordability.maxLtv.maxPurchasePrice, affordability.totalEquity, affordability.assumptions, {
        allowSecondMortgage: true,
      }),
      budget,
      4,
    );
  });

  it("returns zeros instead of NaN when income or equity is missing", () => {
    const noIncome = calculateMortgage({ ...SAMPLE, grossAnnualIncome: 0 });
    assert.equal(noIncome.maxLtv.maxPurchasePrice, 0);
    assert.equal(noIncome.maxLtv.mortgageTotal, 0);
    assert.equal(noIncome.maxLtv.ltv, 0);
    assert.equal(noIncome.maxLtv.affordabilityRatio, 0);
    assert.equal(noIncome.firstOnly.maxPurchasePrice, 0);
    assert.ok(Number.isFinite(noIncome.maxLtv.calculatoryMonthly));

    const noEquity = calculateMortgage({
      freeWealth: 0,
      pillar3a: 0,
      pillar2: 0,
      grossAnnualIncome: 150_000,
    });
    assert.equal(noEquity.maxLtv.maxPurchasePrice, 0);
    assert.equal(noEquity.hardEquity, 0);
    assert.equal(noEquity.firstOnly.realisticMonthly, 0);

    const invalid = calculateMortgage({
      freeWealth: Number.NaN,
      pillar3a: Number.POSITIVE_INFINITY,
      pillar2: -10,
      grossAnnualIncome: Number.NaN,
    });
    assert.equal(invalid.maxLtv.maxPurchasePrice, 0);
    assert.equal(invalid.inputs.freeWealth, 0);
  });

  it("matches a brute-force search of the closed-form affordability roots", () => {
    const cases: Array<{ inputs: MortgageInputs; assumptions?: Partial<MortgageAssumptions> }> = [
      { inputs: SAMPLE },
      { inputs: { ...SAMPLE, grossAnnualIncome: 90_000 } },
      { inputs: { ...SAMPLE, freeWealth: 800_000, grossAnnualIncome: 140_000 } },
      { inputs: SAMPLE, assumptions: { pillar2Mode: "pledge" } },
      { inputs: SAMPLE, assumptions: { includePillar3a: false, includePillar2: false } },
      { inputs: { freeWealth: 50_000, pillar3a: 0, pillar2: 0, grossAnnualIncome: 200_000 } },
    ];
    for (const entry of cases) {
      const assumptions = { ...DEFAULT_MORTGAGE_ASSUMPTIONS, ...entry.assumptions };
      const closed = calculateMortgage(entry.inputs, assumptions);
      close(closed.maxLtv.maxPurchasePrice, bruteForceMaxPrice(entry.inputs, assumptions, true), 3);
      close(closed.firstOnly.maxPurchasePrice, bruteForceMaxPrice(entry.inputs, assumptions, false), 3);
    }
  });

  it("keeps the first-only equity limit when calculatory interest and maintenance are zero", () => {
    const inputs: MortgageInputs = {
      freeWealth: 300_000,
      pillar3a: 0,
      pillar2: 0,
      grossAnnualIncome: 150_000,
    };
    const result = calculateMortgage(inputs, {
      includePillar3a: false,
      includePillar2: false,
      calculatoryInterestRate: 0,
      maintenanceRate: 0,
    });
    const equityLimit = Math.min(
      result.hardEquity / (0.1 + DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate),
      result.totalEquity /
        (1 - DEFAULT_MORTGAGE_ASSUMPTIONS.firstMortgageCeiling + DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate),
    );
    assert.ok(result.maxLtv.maxPurchasePrice > 0);
    close(result.firstOnly.maxPurchasePrice, equityLimit, 6);
    assert.notEqual(result.firstOnly.maxPurchasePrice, 0);
    assert.equal(result.firstOnly.limitingFactor, "equity");
  });

  it("computes first-only financing without a second mortgage or amortization", () => {
    const result = calculateMortgage(SAMPLE);
    assert.equal(result.firstOnly.secondMortgage, 0);
    assert.equal(result.firstOnly.annualAmortization, 0);
    assert.ok(result.firstOnly.maxPurchasePrice <= result.maxLtv.maxPurchasePrice + 1e-6);
    assert.ok(result.firstOnly.ltv <= DEFAULT_MORTGAGE_ASSUMPTIONS.firstMortgageCeiling + 1e-9);
  });

  it("does not deduct a liquidity reserve from hard equity by default", () => {
    const result = calculateMortgage(SAMPLE);
    const expected =
      SAMPLE.freeWealth +
      SAMPLE.pillar3a -
      SAMPLE.pillar3a * DEFAULT_MORTGAGE_ASSUMPTIONS.withdrawalTaxRate -
      SAMPLE.pillar2 * DEFAULT_MORTGAGE_ASSUMPTIONS.withdrawalTaxRate;
    assert.equal(result.assumptions.liquidityReserve, 0);
    close(result.hardEquity, expected, 9);
  });

  it("deducts a manually set liquidity reserve from hard equity", () => {
    const reserve = 10_000;
    const withoutReserve = calculateMortgage(SAMPLE);
    const withReserve = calculateMortgage(SAMPLE, { liquidityReserve: reserve });
    assert.equal(withReserve.assumptions.liquidityReserve, reserve);
    close(withReserve.hardEquity, withoutReserve.hardEquity - reserve, 9);
    assert.ok(withReserve.hardEquity < withoutReserve.hardEquity);
  });
});

describe("purchase price verdict", () => {
  const price = 1_000_000;
  const gross = 300_000;

  it("asks for hard equity when the pension fund pays for everything", () => {
    const check = evaluatePurchasePrice(
      { freeWealth: 0, pillar3a: 0, pillar2: 300_000, grossAnnualIncome: gross },
      { pillar2Mode: "withdrawal" },
      price,
    );
    assert.equal(check.equity, "hard_short");
    assert.equal(check.affordability, "affordable");
  });

  it("counts a pledged pension fund as security", () => {
    const check = evaluatePurchasePrice(
      { freeWealth: 125_000, pillar3a: 0, pillar2: 200_000, grossAnnualIncome: gross },
      { pillar2Mode: "pledge" },
      price,
    );
    assert.equal(check.equity, "covered");
    close(check.pledgedPillar2Used, 100_000);
    close(check.securedShare, 0.2);
  });

  it("never pledges more than the pension fund holds", () => {
    const check = evaluatePurchasePrice(
      { freeWealth: 125_000, pillar3a: 0, pillar2: 50_000, grossAnnualIncome: gross },
      { pillar2Mode: "pledge" },
      price,
    );
    assert.equal(check.pledgedPillar2Used, 50_000);
    assert.equal(check.equity, "short");
  });

  it("does not call a purchase affordable without a recorded income", () => {
    const check = evaluatePurchasePrice(
      { freeWealth: 300_000, pillar3a: 0, pillar2: 0, grossAnnualIncome: 0 },
      {},
      price,
    );
    assert.equal(check.equity, "covered");
    assert.equal(check.affordability, "unknown");
  });

  it("agrees with the maximum price in both pension fund modes", () => {
    for (const pillar2Mode of ["withdrawal", "pledge"] as const) {
      const max = calculateMortgage(SAMPLE, { pillar2Mode }).maxLtv.maxPurchasePrice;
      const check = evaluatePurchasePrice(SAMPLE, { pillar2Mode }, Math.floor(max));
      assert.equal(check.equity, "covered");
      assert.equal(check.affordability, "affordable");
    }
  });
});
