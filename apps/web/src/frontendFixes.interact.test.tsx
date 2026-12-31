import { renderClient, setNativeValue } from "./testRender";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { act } from "react";

import { CashflowBoard } from "./components/CashflowBoard";
import { HubPillar2Years } from "./components/HubPillar2Years";
import { de } from "./i18n/de";
import { regularTotals, salariedPerson, sampleCashflow, sampleExpense } from "./testData";
import type { AccountSnapshot, CashflowView } from "./types";

function testCashflow(): CashflowView {
  return sampleCashflow({
    expenses: [
      sampleExpense(1, "Rent", "housing", "2000", 3, "lease"),
      sampleExpense(2, "Market", "groceries", "400", 1, "weekly shop"),
      sampleExpense(3, "Gym", "leisure", "100", 2),
    ],
    people: [
      salariedPerson(1, "Person A", "5000", "6000"),
      salariedPerson(2, "Person B", "4000", "4800"),
    ],
    householdBase: regularTotals(),
    householdIncl: regularTotals(),
  });
}

function pillar2Account(): AccountSnapshot {
  return {
    key: "pillar2-cash",
    kind: "cash",
    name: "Vested benefits",
    cashBalanceChf: "32000",
    cashUpdatedAt: "2026-06-01T00:00:00Z",
    investedCost: null,
    marketValue: null,
    unrealizedPnl: null,
    realizedPnl: null,
    dividends: null,
    interest: null,
    transactionCount: 0,
    pricesComplete: true,
    cashLines: [],
    cashTotalBase: "32000",
    ownerId: 1,
    category: "pillar2",
    latestPillar2Year: 2026,
    pillar2Entries: [{ year: 2026, valueChf: "32000", updatedAt: "2026-06-01T00:00:00Z" }],
  };
}

describe("expense search and editor", () => {

  it("filters the cash-flow list by a German category label", async () => {
    const { host } = await renderClient(
      createElement(CashflowBoard, {
        cashflow: testCashflow(),
        onEditExpense: () => undefined,
        onDeleteExpense: () => undefined,
        onAddExpense: () => undefined,
      }),
    );
    const search = host.querySelector("#expense-filter") as HTMLInputElement;
    await act(async () => {
      setNativeValue(search, "Lebensmittel");
    });
    assert.match(host.textContent ?? "", /Market/);
    assert.doesNotMatch(host.textContent ?? "", /Rent/);
    assert.doesNotMatch(host.textContent ?? "", /Gym/);
    await act(async () => {
      setNativeValue(search, "weekly shop");
    });
    assert.match(host.textContent ?? "", /Market/);
    assert.doesNotMatch(host.textContent ?? "", /Rent/);
  });

  it("opens a new expense from the expenses card header", async () => {
    let opened = 0;
    const { host } = await renderClient(
      createElement(CashflowBoard, {
        cashflow: testCashflow(),
        onEditExpense: () => undefined,
        onDeleteExpense: () => undefined,
        onAddExpense: () => {
          opened += 1;
        },
      }),
    );
    const add = [...host.querySelectorAll("button")].find((button) => button.textContent === de.cashflow.addExpense);
    assert.ok(add);
    await act(async () => {
      add.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.equal(opened, 1);
  });
});

describe("history card and Pillar 2 edit", () => {

  it("cancels a Pillar 2 edit from the button and from Escape", async () => {
    const saved: string[] = [];
    const { host } = await renderClient(
      createElement(HubPillar2Years, {
        account: pillar2Account(),
        pending: false,
        onSave: (_key, _year, value) => {
          saved.push(value);
        },
        onDelete: () => undefined,
      }),
    );
    const edit = host.querySelector(`button[aria-label="${de.hub.pillar2Edit.replace("{year}", "2026")}"]`);
    assert.ok(edit);
    await act(async () => {
      edit.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.ok([...host.querySelectorAll("button")].some((button) => button.textContent === de.hub.pillar2Cancel));
    const cancel = [...host.querySelectorAll("button")].find((button) => button.textContent === de.hub.pillar2Cancel);
    assert.ok(cancel);
    await act(async () => {
      cancel.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.equal(host.querySelector(`button[aria-label="${de.hub.pillar2Edit.replace("{year}", "2026")}"]`) !== null, true);
    const editAgain = host.querySelector(`button[aria-label="${de.hub.pillar2Edit.replace("{year}", "2026")}"]`);
    assert.ok(editAgain);
    await act(async () => {
      editAgain.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    const form = host.querySelector("form");
    assert.ok(form);
    await act(async () => {
      form.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    assert.equal(saved.length, 0);
    assert.ok(host.querySelector(`button[aria-label="${de.hub.pillar2Edit.replace("{year}", "2026")}"]`));
  });

  it("prefills a Pillar 2 edit amount with a de-CH decimal point", async () => {
    const account = {
      ...pillar2Account(),
      pillar2Entries: [{ year: 2026, valueChf: "32000.50", updatedAt: "2026-06-01T00:00:00Z" }],
    };
    const { host } = await renderClient(
      createElement(HubPillar2Years, {
        account,
        pending: false,
        onSave: () => undefined,
        onDelete: () => undefined,
      }),
    );
    const edit = host.querySelector(`button[aria-label="${de.hub.pillar2Edit.replace("{year}", "2026")}"]`);
    assert.ok(edit);
    await act(async () => {
      edit.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    const input = host.querySelector(`input[aria-label="${de.hub.pillar2Value}"]`) as HTMLInputElement | null;
    assert.ok(input);
    assert.equal(input.value, "32000.50");
    assert.equal(input.value.includes(","), false);
  });
});
