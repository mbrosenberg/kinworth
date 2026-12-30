import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { pillar3aMaximum } from "./lib/pillar3a";
import {
  chartTickMonths,
  clampHorizonYears,
  DEFAULT_PROJECTION_ASSUMPTIONS,
  DEFAULT_PROJECTION_HORIZON_YEARS,
  effectiveMonthlyRate,
  mergeProjectionAssumptions,
  projectWealth,
  QUICK_PROJECTION_HORIZON_YEARS,
  type ProjectionStart,
} from "./lib/projection";

const START: ProjectionStart = {
  cash: 40_000,
  investedFree: 180_000,
  pillar3a: 45_000,
  pillar2: 90_000,
  pillar3aPersonCount: 2,
};

const AS_OF = new Date(2026, 11, 22);

function close(actual: number, expected: number, digits = 6): void {
  assert.ok(
    Math.abs(actual - expected) <= 10 ** -digits,
    `expected ${actual} to be close to ${expected}`,
  );
}

describe("wealth projection engine", () => {
  it("uses the documented default returns", () => {
    assert.equal(DEFAULT_PROJECTION_ASSUMPTIONS.investedFreeReturn, 0.05);
    assert.equal(DEFAULT_PROJECTION_ASSUMPTIONS.pillar3aReturn, 0.05);
    assert.equal(DEFAULT_PROJECTION_ASSUMPTIONS.cashReturn, 0.005);
    assert.equal(DEFAULT_PROJECTION_ASSUMPTIONS.pillar2Return, 0.02);
    assert.equal(DEFAULT_PROJECTION_ASSUMPTIONS.horizonYears, 5);
    assert.equal(DEFAULT_PROJECTION_HORIZON_YEARS, 5);
    assert.deepEqual([...QUICK_PROJECTION_HORIZON_YEARS], [2, 3, 5, 10, 15, 20]);
  });

  it("clamps the planning horizon to whole years from one through twenty", () => {
    assert.equal(clampHorizonYears(1), 1);
    assert.equal(clampHorizonYears(20), 20);
    assert.equal(clampHorizonYears(0), 1);
    assert.equal(clampHorizonYears(21), 20);
    assert.equal(clampHorizonYears(7.4), 7);
    assert.equal(clampHorizonYears(Number.NaN), 5);
    assert.equal(mergeProjectionAssumptions({ horizonYears: 15 }).horizonYears, 15);
    assert.equal(mergeProjectionAssumptions({}).horizonYears, 5);
    assert.equal(mergeProjectionAssumptions({ horizonYears: 10 }).horizonYears, 10);
  });

  it("spaces chart ticks so long horizons keep today and the final year", () => {
    assert.deepEqual(chartTickMonths(5), [0, 12, 24, 36, 48, 60]);
    assert.deepEqual(chartTickMonths(10), [0, 24, 48, 72, 96, 120]);
    assert.deepEqual(chartTickMonths(15), [0, 24, 48, 72, 96, 120, 144, 180]);
    assert.deepEqual(chartTickMonths(20), [0, 48, 96, 144, 192, 240]);
  });

  it("compounds twelve months to the exact annual rate when contributions are zero", () => {
    const start: ProjectionStart = {
      ...START,
      cash: 10_000,
      investedFree: 20_000,
      pillar3a: 8_000,
      pillar2: 12_000,
    };
    const result = projectWealth(
      start,
      {
        monthlyCash: 0,
        monthlyInvestedFree: 0,
        pillar3aAnnual: 0,
        annualPillar2Contribution: 0,
        investedFreeReturn: 0.08,
        pillar3aReturn: 0.07,
        cashReturn: 0.005,
        pillar2Return: 0.015,
      },
      AS_OF,
    );
    const year = result.points[12];
    close(year.cash, start.cash * (1 + 0.005));
    close(year.investedFree, start.investedFree * (1 + 0.08));
    close(year.pillar3a, start.pillar3a * (1 + 0.07));
    close(year.pillar2, start.pillar2 * (1 + 0.015));
    close(year.totalWealth, year.cash + year.investedFree + year.pillar3a + year.pillar2);
    close(year.totalContributed, start.cash + start.investedFree + start.pillar3a + start.pillar2);
    close(year.returnEffect, year.totalWealth - year.totalContributed);
  });

  it("uses effective monthly compounding rather than dividing the annual rate by twelve", () => {
    const monthly = effectiveMonthlyRate(0.08);
    close(monthly, (1.08) ** (1 / 12) - 1, 12);
    assert.ok(Math.abs(monthly - 0.08 / 12) > 1e-5);
  });

  it("compounds invested wealth for fifteen and twenty years", () => {
    const start: ProjectionStart = {
      ...START,
      cash: 0,
      investedFree: 10_000,
      pillar3a: 0,
      pillar2: 0,
    };
    const assumptions = {
      monthlyCash: 0,
      monthlyInvestedFree: 0,
      pillar3aAnnual: 0,
      annualPillar2Contribution: 0,
      investedFreeReturn: 0.08,
      cashReturn: 0,
      pillar3aReturn: 0,
      pillar2Return: 0,
    };
    const fifteen = projectWealth(
      start,
      { ...assumptions, horizonYears: 15 },
      AS_OF,
    );
    const twenty = projectWealth(
      start,
      { ...assumptions, horizonYears: 20 },
      AS_OF,
    );
    assert.equal(fifteen.points.length, 15 * 12 + 1);
    assert.equal(twenty.points.length, 20 * 12 + 1);
    close(fifteen.points[180].investedFree, start.investedFree * 1.08 ** 15);
    close(twenty.points[240].investedFree, start.investedFree * 1.08 ** 20);
    close(twenty.points[240].totalWealth, twenty.points[240].investedFree);
  });

  it("adds contributions without return when every rate is zero", () => {
    const result = projectWealth(
      START,
      {
        cashReturn: 0,
        investedFreeReturn: 0,
        pillar3aReturn: 0,
        pillar2Return: 0,
        monthlyCash: 100,
        monthlyInvestedFree: 200,
        pillar3aAnnual: 600,
        annualPillar2Contribution: 1_200,
      },
      AS_OF,
    );
    const month = result.points[12];
    close(month.cash, START.cash + 12 * 100);
    close(month.investedFree, START.investedFree + 12 * 200);
    close(month.pillar3a, START.pillar3a + 12 * 50);
    close(month.pillar2, START.pillar2 + 12 * 100);
    close(month.returnEffect, 0);
  });

  it("clamps negative and NaN inputs and keeps buckets non-negative", () => {
    const merged = mergeProjectionAssumptions({
      monthlyCash: -50,
      monthlyInvestedFree: Number.NaN,
      pillar3aAnnual: Number.POSITIVE_INFINITY,
      annualPillar2Contribution: -1,
      investedFreeReturn: Number.NaN,
      cashReturn: -2,
    });
    assert.equal(merged.monthlyCash, 0);
    assert.equal(merged.monthlyInvestedFree, 0);
    assert.equal(merged.pillar3aAnnual, 0);
    assert.equal(merged.annualPillar2Contribution, 0);
    assert.equal(merged.investedFreeReturn, DEFAULT_PROJECTION_ASSUMPTIONS.investedFreeReturn);
    assert.ok(merged.cashReturn > -1);

    const result = projectWealth(
      { ...START, cash: Number.NaN, investedFree: -10, pillar3a: Number.POSITIVE_INFINITY },
      { cashReturn: -0.5, monthlyCash: 0, monthlyInvestedFree: 0, pillar3aAnnual: 0, annualPillar2Contribution: 0 },
      AS_OF,
    );
    for (const point of result.points) {
      assert.ok(point.cash >= 0);
      assert.ok(point.investedFree >= 0);
      assert.ok(point.pillar3a >= 0);
      assert.ok(point.pillar2 >= 0);
      assert.equal(Number.isFinite(point.totalWealth), true);
    }
  });

  it("flags Pillar 3a contributions above the legal annual cap without discarding them", () => {
    const result = projectWealth(
      START,
      { pillar3aAnnual: 15_600 },
      AS_OF,
    );
    assert.equal(result.pillar3aAnnualCap, 7258 * 2);
    assert.equal(result.pillar3aExceedsCap, true);
    close(
      result.points[1].pillar3a,
      Math.max(0, START.pillar3a * (1 + effectiveMonthlyRate(0.05)) + 15_600 / 12),
    );
  });

  it("uses the pillar 3a maximum of the calendar year", () => {
    assert.equal(pillar3aMaximum(2020), 7056);
    assert.equal(pillar3aMaximum(2024), 7056);
    assert.equal(pillar3aMaximum(2026), 7258);
    assert.equal(pillar3aMaximum(2027), 7373);
    assert.equal(pillar3aMaximum(2040), 7373);
    assert.equal(projectWealth(START, {}, new Date(2027, 0, 1)).pillar3aAnnualCap, 2 * 7373);
  });

  it("adds one and two statutory Pillar 3a maxima exactly at a zero return", () => {
    for (const annual of [pillar3aMaximum(2026), 2 * pillar3aMaximum(2026)]) {
      const result = projectWealth(
        { ...START, pillar3a: 0, pillar3aPersonCount: 2 },
        {
          pillar3aAnnual: annual,
          pillar3aReturn: 0,
          cashReturn: 0,
          investedFreeReturn: 0,
          pillar2Return: 0,
          monthlyCash: 0,
          monthlyInvestedFree: 0,
          annualPillar2Contribution: 0,
        },
        AS_OF,
      );
      close(result.points[12].pillar3a, annual);
    }
  });

  it("compounds statutory Pillar 3a maxima over ten and twenty years", () => {
    const monthlyRate = effectiveMonthlyRate(0.07);
    for (const annual of [pillar3aMaximum(2026), 2 * pillar3aMaximum(2026)]) {
      for (const years of [10, 20]) {
        const result = projectWealth(
          { ...START, pillar3a: 0 },
          {
            pillar3aAnnual: annual,
            pillar3aReturn: 0.07,
            horizonYears: years,
          },
          AS_OF,
        );
        close(result.points[years * 12].pillar3a, compoundedPillar3a(0, annual, monthlyRate, years * 12));
      }
    }
  });

});

function compoundedPillar3a(start: number, annual: number, monthlyRate: number, months: number): number {
  const monthly = annual / 12;
  let value = start;
  for (let month = 0; month < months; month += 1) {
    value = Math.max(0, value * (1 + monthlyRate) + monthly);
  }
  return value;
}
