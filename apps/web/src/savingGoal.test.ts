import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { monthAfter, monthsBetween } from "./lib/months";
import { goalOutlook } from "./lib/savingGoal";

const TODAY = "2026-12-31";
const journey = { target: 45000, saved: 18000, monthly: 900, dueMonth: "2028-12" };

describe("saving goal", () => {
  it("counts months across years without skipping short ones", () => {
    assert.equal(monthAfter(TODAY, 2), "2027-02-01");
    assert.equal(monthsBetween(TODAY, "2028-12"), 24);
  });

  it("says how late a goal is and what would bring it back in time", () => {
    const outlook = goalOutlook(journey, TODAY);
    assert.equal(outlook.monthsLeft, 30);
    assert.equal(outlook.monthsLate, 6);
    assert.equal(outlook.late, true);
    assert.equal(outlook.neededMonthly, 1125);
    assert.equal(outlook.progress, 0.4);
  });

  it("is on track when the needed amount is saved", () => {
    const outlook = goalOutlook({ ...journey, monthly: 1125 }, TODAY);
    assert.deepEqual([outlook.monthsLeft, outlook.monthsLate, outlook.late], [24, 0, false]);
  });

  it("does not add a month for a rounding difference", () => {
    assert.equal(goalOutlook({ target: 0.3, saved: 0, monthly: 0.1, dueMonth: null }, TODAY).monthsLeft, 3);
  });

  it("knows a goal without saving, one without a date, and one that is reached", () => {
    const idle = goalOutlook({ ...journey, monthly: 0 }, TODAY);
    assert.deepEqual([idle.monthsLeft, idle.monthsLate, idle.late], [null, null, true]);
    assert.equal(goalOutlook({ ...journey, dueMonth: null }, TODAY).late, false);
    const reached = goalOutlook({ ...journey, saved: 50000, dueMonth: "2020-01" }, TODAY);
    assert.deepEqual([reached.monthsLeft, reached.late, reached.progress, reached.neededMonthly], [0, false, 1, null]);
  });

  it("is late once the month has passed", () => {
    const outlook = goalOutlook({ ...journey, dueMonth: "2026-01" }, TODAY);
    assert.deepEqual([outlook.late, outlook.monthsLate, outlook.neededMonthly], [true, 30, null]);
  });
});
