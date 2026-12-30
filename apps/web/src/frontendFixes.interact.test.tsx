import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { act } from "react";
import { installTestDom } from "./installTestDom";

import { CashflowBoard } from "./components/CashflowBoard";
import { HubPillar2Years } from "./components/HubPillar2Years";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import type {
  AccountSnapshot,
  CashflowView,
  FamilyMember,
  PersonCashflow,
  RecurringExpenseView,
} from "./types";

async function renderClient(node: ReturnType<typeof createElement>) {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
  });
  return { host, root };
}

function setNativeValue(element: HTMLInputElement | HTMLSelectElement, value: string) {
  const proto = element instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  const tracker = (element as unknown as { _valueTracker?: { setValue: (next: string) => void } })._valueTracker;
  tracker?.setValue(element.value);
  setter?.call(element, value);
  element.dispatchEvent(new window.InputEvent("input", { bubbles: true, data: value, inputType: "insertText" }));
  element.dispatchEvent(new window.Event("change", { bubbles: true }));
}

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

function person(memberId: number, name: string, monthlyNet: string, monthlyGross: string): PersonCashflow {
  return {
    memberId,
    name,
    kind: "person",
    currency: "CHF",
    monthlyGross,
    monthlyNet,
    salaryMonths: 12,
    annualBonusGross: "0",
    annualBonusNet: "0",
    monthlyGrossBase: monthlyGross,
    monthlyNetBase: monthlyNet,
    annualBonusGrossBase: "0",
    annualBonusNetBase: "0",
    annualGrossBase: String(Number(monthlyGross) * 12),
    annualNetBase: String(Number(monthlyNet) * 12),
    avgMonthlyNetBase: monthlyNet,
    deductionRatePct: "16.666666",
    missingFx: false,
    hasIncome: true,
  };
}

function expense(
  id: number,
  name: string,
  category: string,
  monthlyBase: string,
  ownerId: number | null,
  notes: string | null = null,
): RecurringExpenseView {
  return {
    id,
    name,
    category,
    amount: monthlyBase,
    currency: "CHF",
    frequency: "monthly",
    ownerId,
    notes,
    monthlyNative: monthlyBase,
    annualNative: String(Number(monthlyBase) * 12),
    amountBase: monthlyBase,
    monthlyBase,
    annualBase: String(Number(monthlyBase) * 12),
    missingFx: false,
  };
}

function sampleCashflow(): CashflowView {
  const people = [person(1, "Person A", "5000", "6000"), person(2, "Person B", "4000", "4800")];
  const totals = {
    monthlyNetIncome: "9000",
    monthlyExpenses: "2550",
    monthlySurplus: "6450",
    savingsRatePct: "71.666666",
    annualGrossIncome: "129600",
    annualNetIncome: "108000",
    annualExpenses: "30600",
    annualSavings: "77400",
  };
  return {
    baseCurrency: "CHF",
    members,
    incomes: [],
    expenses: [
      expense(1, "Rent", "housing", "2000", 3, "lease"),
      expense(2, "Market", "groceries", "400", 1, "weekly shop"),
      expense(3, "Gym", "leisure", "100", 2),
    ],
    people,
    householdBase: totals,
    householdIncl: totals,
    categories: [],
    jointSplitBase: { monthlyJointExpenses: "2000", equal: [], proportional: [] },
    jointSplitIncl: { monthlyJointExpenses: "2000", equal: [], proportional: [] },
    missingFx: false,
  };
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
        cashflow: sampleCashflow(),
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
        cashflow: sampleCashflow(),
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
