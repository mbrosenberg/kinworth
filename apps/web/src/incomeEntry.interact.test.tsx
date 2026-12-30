import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { installTestDom } from "./installTestDom";

import { CashflowEntryEditor } from "./components/CashflowEntryEditor";
import { MonthlyUpdateCard } from "./components/MonthlyUpdateCard";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import type { MonthlyEntry } from "./monthlyUpdate";
import type {
  AccountSnapshot,
  MemberIncomeInput,
  MemberIncomeView,
  RecurringExpenseInput,
  RecurringExpenseView,
} from "./types";

async function renderClient(node: ReturnType<typeof createElement>) {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  await act(async () => {
    createRoot(host).render(createElement(I18nProvider, { initial: "de" }, node));
  });
  return host;
}

async function type(input: HTMLInputElement, value: string) {
  await act(async () => {
    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
    setter?.call(input, value);
    input.dispatchEvent(new window.Event("input", { bubbles: true }));
  });
}

function field(host: HTMLElement, label: string): HTMLInputElement {
  const match = [...host.querySelectorAll("label")].find((item) => item.textContent?.startsWith(label));
  const input = match?.querySelector("input");
  assert.ok(input, `missing field ${label}`);
  return input;
}

async function submit(host: HTMLElement) {
  await act(async () => {
    host.querySelector("form")?.dispatchEvent(new window.Event("submit", { bubbles: true, cancelable: true }));
  });
}

async function renderIncome(incomes: MemberIncomeView[], saved: MemberIncomeInput[]) {
  return renderClient(
    createElement(CashflowEntryEditor, {
      kind: "income",
      members: [{ id: 1, name: "Person A", kind: "person", sortOrder: 1 }],
      incomes,
      expense: null,
      expenseCategories: [],
      savingCategories: [],
      pending: false,
      onKindChange: () => undefined,
      onSaveExpense: () => undefined,
      onSaveIncome: (_memberId: number, input: MemberIncomeInput) => {
        saved.push(input);
      },
      onCancel: () => undefined,
    }),
  );
}

describe("income entry", () => {
  it("asks for the gross salary instead of copying the net salary", async () => {
    const saved: MemberIncomeInput[] = [];
    const host = await renderIncome([], saved);
    await type(field(host, de.cashflowEntry.salaryNet), "6000");
    await submit(host);
    assert.equal(saved.length, 0);
    assert.ok(host.textContent?.includes(de.cashflowEntry.invalidIncome));

    await type(field(host, de.cashflowEntry.salaryGross), "7000");
    await submit(host);
    assert.equal(saved[0].monthlyGross, "7000");
    assert.equal(saved[0].monthlyNet, "6000");
  });

  it("keeps the currency and the gross amounts of a stored income", async () => {
    const saved: MemberIncomeInput[] = [];
    const stored: MemberIncomeView = {
      memberId: 1,
      monthlyGross: "7000",
      monthlyNet: "6000",
      monthlyAllowance: "0",
      salaryMonths: 12,
      annualBonusGross: "900",
      annualBonusNet: "800",
      currency: "EUR",
      updatedAt: "2024-06-01T00:00:00Z",
    };
    const host = await renderIncome([stored], saved);
    await submit(host);
    assert.equal(saved[0].currency, "EUR");
    assert.equal(saved[0].monthlyGross, "7000");
    assert.equal(saved[0].annualBonusGross, "900");
  });
});

describe("expense entry", () => {
  const members = [
    { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
    { id: 3, name: "Household", kind: "joint", sortOrder: 3 },
  ];

  async function renderExpense(expense: RecurringExpenseView | null, saved: RecurringExpenseInput[]) {
    return renderClient(
      createElement(CashflowEntryEditor, {
        kind: "expense",
        members,
        incomes: [],
        expense,
        expenseCategories: [],
        savingCategories: [],
        pending: false,
        onKindChange: () => undefined,
        onSaveExpense: (input: RecurringExpenseInput) => {
          saved.push(input);
        },
        onSaveIncome: () => undefined,
        onCancel: () => undefined,
      }),
    );
  }

  it("rejects an amount of zero and saves a positive one", async () => {
    const saved: RecurringExpenseInput[] = [];
    const host = await renderExpense(null, saved);
    await type(field(host, de.cashflowEntry.name), "Rent");
    await type(field(host, "Betrag"), "0");
    await submit(host);
    assert.equal(saved.length, 0);
    await type(field(host, "Betrag"), "1500");
    await submit(host);
    assert.equal(saved[0].name, "Rent");
    assert.equal(saved[0].amount, "1500");
    assert.equal(saved[0].ownerId, 1);
  });

  it("keeps a shared expense shared", async () => {
    const saved: RecurringExpenseInput[] = [];
    const stored = {
      id: 7,
      name: "Rent",
      category: "housing",
      amount: "1500",
      currency: "CHF",
      frequency: "monthly",
      ownerId: 3,
      notes: null,
    } as unknown as RecurringExpenseView;
    const host = await renderExpense(stored, saved);
    await submit(host);
    assert.equal(saved[0].ownerId, 3);
  });
});

describe("monthly update card", () => {
  it("keeps the typed amount when saving failed and clears it afterwards", async () => {
    const account = {
      key: "Travel",
      kind: "cash",
      name: "Travel",
      cashBalanceChf: "0",
      cashLines: [{ currency: "EUR", amount: "100", amountBase: "95", updatedAt: "", missingFx: false }],
      ownerId: null,
    } as unknown as AccountSnapshot;
    const calls: MonthlyEntry[][] = [];
    const answers = [false, true];
    const host = await renderClient(
      createElement(MonthlyUpdateCard, {
        accounts: [account],
        members: [],
        monthLabel: "Juni",
        yearLabel: "2024",
        pending: false,
        onSave: async (entries: MonthlyEntry[]) => {
          calls.push(entries);
          return answers.shift() ?? true;
        },
      }),
    );
    const input = host.querySelector("input");
    const save = host.querySelector("button");
    assert.ok(input && save);
    await type(input, "150");
    await act(async () => save.click());
    assert.equal(input.value, "150");
    await act(async () => save.click());
    assert.equal(input.value, "100");
    assert.deepEqual(calls[0], [{ kind: "cash", accountKey: "Travel", currency: "EUR", amount: "150" }]);
  });
});
