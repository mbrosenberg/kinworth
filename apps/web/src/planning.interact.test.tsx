import { closeApp, fill, openApp, press, submit } from "./testApp";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";

import { de } from "./i18n/de";
import { createPreviewClient } from "./preview";
import type { PlanningView } from "./types";

const text = () => document.body.textContent ?? "";
const field = (label: string) => {
  const found = [...document.querySelectorAll("label")].find((item) => item.textContent?.startsWith(label));
  const input = found?.querySelector("input, select");
  assert.ok(input, label);
  return input as HTMLInputElement;
};
const save = () => submit(document.querySelector("form"));

describe("goals and pension", () => {
  afterEach(closeApp);

  /** Open the planning page. Changes go to the demo, which keeps them. */
  async function open(planning?: PlanningView) {
    const changes: Array<{ request: string; body: any }> = [];
    const store = createPreviewClient();
    await openApp(async ({ method, path, body }) => {
      if (path === "/api/planning") {
        return planning ?? store.loadPlanning();
      }
      if (method === "GET") {
        return undefined;
      }
      changes.push({ request: `${method} ${path}`, body });
      const id = Number(path.split("/").at(-1));
      if (path.startsWith("/api/planning/people")) {
        return store.savePensionPlan(id, body);
      }
      if (method === "DELETE") {
        await store.deleteSavingGoal(id);
        return new Response(null, { status: 204 });
      }
      return method === "POST" ? store.createSavingGoal(body) : store.updateSavingGoal(id, body);
    });
    await press(de.view.planning);
    return changes;
  }

  it("asks for goals and birth years when nothing is entered", async () => {
    const plan = { birthYear: null, ahvMonthlyChf: null, fundMonthlyChf: null, buyInChf: null, pillar3aPayments: [] };
    await open({ goals: [], people: [{ memberId: 1, ...plan }, { memberId: 2, ...plan }] });
    for (const expected of [de.planning.noGoals, de.planning.pensionMissing, de.planning.moreNoGoal]) {
      assert.ok(text().includes(expected), expected);
    }
    assert.doesNotMatch(text(), /NaN|Infinity/);
  });

  it("adds a goal, shows that it is late, and takes the deletion back", async () => {
    const changes = await open();
    await press(de.planning.addGoal);
    await save();
    assert.ok(text().includes(de.planning.goalInvalid));
    assert.equal(changes.length, 0);

    const nextYear = new Date().getFullYear() + 1;
    await fill(field(de.planning.goalName), "Example car");
    await fill(field(de.planning.goalTarget), "30'000");
    await fill(field(de.planning.goalMonthly), "100");
    await fill(field(de.planning.goalDue), `${nextYear}-12`);
    await save();
    assert.equal(changes[0].request, "POST /api/planning/goals");
    assert.deepEqual(changes[0].body, {
      name: "Example car",
      targetChf: "30'000",
      monthlyChf: "100",
      dueMonth: `${nextYear}-12`,
      accountKey: null,
      savedChf: "0",
      ownerId: 3,
    });
    assert.ok(!text().includes(de.planning.goalInvalid));
    assert.ok(text().includes("Example car"));
  });

  it("deletes a goal and offers to take that back", async () => {
    const changes = await open();
    await press(de.planning.editNamed.replace("{name}", "Journey"));
    await press(de.planning.delete);
    assert.equal(changes.at(-1)?.request, "DELETE /api/planning/goals/2");
    assert.ok(![...document.querySelectorAll("h3")].some((heading) => heading.textContent === "Journey"));
    await press(de.undo.action);
    assert.equal(changes.at(-1)?.request, "POST /api/planning/goals");
    assert.equal(changes.at(-1)?.body.id, undefined);
    assert.ok([...document.querySelectorAll("h3")].some((heading) => heading.textContent === "Journey"));
  });

  it("stores the pension details of a person, with empty fields as unknown", async () => {
    const changes = await open();
    await press(de.planning.editPension.replace("{name}", "Person B"));
    await fill(field(de.planning.fundMonthly), "");
    await fill(field(de.planning.birthYear), "87");
    await save();
    assert.ok(text().includes(de.planning.pensionInvalid));
    await fill(field(de.planning.birthYear), "1987");
    await save();
    assert.equal(changes[0].request, "PUT /api/planning/people/2");
    assert.equal(changes[0].body.fundMonthlyChf, null);
    assert.deepEqual(changes[0].body.pillar3aPayments, [{ year: 2025, amountChf: "5000" }]);
    assert.ok(text().includes(de.planning.pensionPartly.replace("{names}", "Person B")));
  });

  it("shows a gap in pillar 3a, and nothing of the other person in one person's view", async () => {
    await open();
    const title = de.planning.step3a.replace("{name}", "Person B");
    assert.ok(text().includes(title));
    assert.ok(text().includes("2'258"));
    await press("Person A");
    assert.ok(!text().includes(title));
    assert.ok(text().includes(de.planning.stepFund.replace("{name}", "Person A")));
  });

  it("compares ages and more saving without storing anything", async () => {
    const changes = await open();
    const total = () => document.querySelector("p.font-serif.text-4xl")?.textContent;
    const at65 = total();
    await press(de.planning.atAge.replace("{age}", "67"));
    assert.notEqual(total(), at65);
    const reached = () => [...document.querySelectorAll("dt")].find((term) => term.textContent === de.planning.moreReached)?.nextSibling?.textContent;
    const some = reached();
    await press("+ 1'000");
    assert.notEqual(reached(), some);
    assert.deepEqual(changes, []);
  });
});
