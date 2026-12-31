import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { DEFAULT_PENSION_ASSUMPTIONS, pensionIncome, type PensionPerson, type PensionWealth } from "./lib/pension";
import { pillar3aBackPayment } from "./lib/pillar3a";
import { mergePensionAssumptions, pensionAssumptionsAreDefault } from "./pensionAssumptions";

const flat = { ...DEFAULT_PENSION_ASSUMPTIONS, returnRate: 0, inflation: 0 };
const nothing: PensionWealth = { start: 0, monthly: 0, goals: [] };
const person = (birthYear: number, ahvMonthly: number | null, fundMonthly: number | null): PensionPerson => ({
  birthYear,
  ahvMonthly,
  fundMonthly,
});

function income(people: PensionPerson[], wealth = nothing, assumptions = flat, age: 63 | 65 | 67 = 65, year = 2027) {
  const result = pensionIncome(people, wealth, assumptions, age, year);
  assert.ok(result);
  return result;
}

describe("income after work", () => {
  it("pays the AHV pension thirteen times a year", () => {
    assert.equal(income([person(1987, 2400, null)]).ahv, 2600);
  });

  it("lowers and raises the pensions with the age", () => {
    const early = income([person(1987, 1200, 1000)], nothing, flat, 63);
    assert.equal(early.ahv.toFixed(2), "1123.20");
    assert.equal(early.fund, 880);
    const late = income([person(1987, 1200, 1000)], nothing, flat, 67);
    assert.equal(late.ahv.toFixed(2), "1440.40");
    assert.equal(late.fund, 1120);
  });

  it("limits the AHV of a married couple, but not of two single people", () => {
    const couple = [person(1987, 2560, null), person(1988, 2560, null)];
    assert.equal(income(couple).ahv, (3840 * 13) / 12);
    assert.equal(income(couple, nothing, { ...flat, married: false }).ahv, (5120 * 13) / 12);
    assert.equal(income(couple, nothing, flat, 65, 2026).ahv, (3780 * 13) / 12);
  });

  it("waits until the youngest person has reached the age", () => {
    assert.equal(income([person(1960, 1, 1), person(1980, 1, 1)]).years, 18);
    assert.equal(income([person(1950, 1, 1)]).years, 0);
  });

  it("saves until then and uses the wealth up by 90, after the goals took their part", () => {
    const wealth = { start: 60_000, monthly: 500, goals: [{ monthly: 200, months: 12 }] };
    const result = income([person(1972, null, null)], wealth);
    assert.equal(result.capital, 60_000 + 500 * 120 - 200 * 12);
    assert.equal(result.wealth, result.capital / 300);
  });

  it("never lets a goal take more than what is saved", () => {
    const wealth = { start: 1000, monthly: 100, goals: [{ monthly: 900, months: 6 }] };
    assert.equal(income([person(1963, null, null)], wealth).capital, 1000 + 100 * 6);
  });

  it("states pension fund and return in today's money", () => {
    const real = { ...flat, returnRate: 0.03, inflation: 0.01 };
    const result = income([person(1972, null, 1000)], { ...nothing, start: 1000 }, real);
    assert.equal(result.fund.toFixed(4), (1000 / 1.01 ** 10).toFixed(4));
    assert.equal(result.capital.toFixed(4), (1000 * (1.03 / 1.01) ** 10).toFixed(4));
    assert.ok(result.wealth * 300 > result.capital);
  });

  it("knows nothing without a birth year", () => {
    assert.equal(pensionIncome([], nothing, flat, 65, 2027), null);
  });
});

describe("pillar 3a back payment", () => {
  it("lists the recorded gaps since 2025, and leaves unknown years out", () => {
    const back = pillar3aBackPayment([{ year: 2025, amount: 5000 }], 2027);
    assert.deepEqual(back.gaps, [{ year: 2025, amount: 2258, until: 2035 }]);
    assert.equal(back.possible, 2258);
    assert.equal(back.yearPaid, false);
  });

  it("allows one yearly contribution at most and needs the current year first", () => {
    const payments = [
      { year: 2025, amount: 0 },
      { year: 2026, amount: 0 },
      { year: 2027, amount: 7373 },
    ];
    const back = pillar3aBackPayment(payments, 2027);
    assert.equal(back.gaps.length, 2);
    assert.equal(back.possible, 7373);
    assert.equal(back.yearPaid, true);
  });

  it("drops a gap after ten years", () => {
    assert.deepEqual(pillar3aBackPayment([{ year: 2025, amount: 0 }], 2036).gaps, []);
    assert.equal(pillar3aBackPayment([{ year: 2025, amount: 0 }], 2035).gaps.length, 1);
  });
});

describe("pension assumptions", () => {
  it("ignores stored values that make no sense", () => {
    const merged = mergePensionAssumptions({ returnRate: Number.NaN, inflation: 5, married: "yes" as never });
    assert.deepEqual(merged, { ...DEFAULT_PENSION_ASSUMPTIONS, inflation: 0.2 });
    assert.equal(pensionAssumptionsAreDefault(mergePensionAssumptions(null)), true);
    assert.equal(pensionAssumptionsAreDefault({ ...DEFAULT_PENSION_ASSUMPTIONS, needShare: 0.8 }), false);
  });
});
