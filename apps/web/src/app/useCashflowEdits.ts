import { useState } from "react";

import type { CashflowEntryKind } from "../components/CashflowEntryEditor";
import type {
  CashflowCategory,
  CashflowCategoryKind,
  CashflowView,
  MemberIncomeInput,
  RecurringExpenseInput,
  RecurringExpenseView,
  RecurringSavingInput,
  RecurringSavingView,
  RecurringTaxView,
} from "../types";
import { allocationToInput, expenseToInput, incomeUndoRows, type AllocationKind } from "../undo";
import type { Ledger, LedgerChange } from "./useLedger";

/** What the cash-flow drawer edits. Without an item it creates one of `kind`. */
export interface CashflowEntry {
  kind: CashflowEntryKind;
  expense?: RecurringExpenseView;
  saving?: RecurringSavingView;
  tax?: RecurringTaxView;
  memberId?: number;
}

export type CashflowEdits = ReturnType<typeof useCashflowEdits>;

/** Changes to income, expenses, savings, taxes, and their categories. */
export function useCashflowEdits(ledger: Ledger, cashflow: CashflowView | null) {
  const { clientRef, notices, mutate, reloadCashflow, showChange, undo } = ledger;
  const [entry, setEntry] = useState<CashflowEntry | null>(null);
  const [categoriesOpen, setCategoriesOpen] = useState(false);
  const [categoryKind, setCategoryKind] = useState<CashflowCategoryKind>("expense");
  const [pending, setPending] = useState(false);

  function change(action: LedgerChange) {
    setPending(true);
    return mutate(action, reloadCashflow).finally(() => setPending(false));
  }

  function closeEntry() {
    setEntry(null);
  }

  function manageCategories(kind: CashflowCategoryKind) {
    setCategoryKind(kind);
    setCategoriesOpen(true);
  }

  async function saveIncome(memberId: number, input: MemberIncomeInput) {
    const rows = incomeUndoRows([{ memberId, input }], cashflow?.incomes ?? []);
    const ok = await change(async (client) => {
      await client.upsertMemberIncome(memberId, input);
      closeEntry();
    });
    if (ok && rows.length > 0) {
      undo.offer({ kind: "saved", action: { type: "income", rows } });
    }
  }

  async function saveExpense(previous: RecurringExpenseView | undefined, input: RecurringExpenseInput) {
    const ok = await change(async (client) => {
      await (previous ? client.updateExpense(previous.id, input) : client.createExpense(input));
      closeEntry();
    });
    if (ok && previous) {
      undo.offer({
        kind: "saved",
        action: { type: "expenseUpdate", id: previous.id, previous: expenseToInput(previous) },
      });
    }
  }

  async function saveAllocation(
    kind: AllocationKind,
    previous: RecurringSavingView | undefined,
    input: RecurringSavingInput,
  ) {
    const ok = await change(async (client) => {
      if (kind === "saving") {
        await (previous ? client.updateSaving(previous.id, input) : client.createSaving(input));
      } else {
        await (previous ? client.updateTax(previous.id, input) : client.createTax(input));
      }
      closeEntry();
    });
    if (ok && previous) {
      undo.offer({
        kind: "saved",
        action: { type: "allocationUpdate", kind, id: previous.id, previous: allocationToInput(previous) },
      });
    }
  }

  async function deleteExpense(previous: RecurringExpenseView) {
    const ok = await mutate((client) => client.deleteExpense(previous.id), reloadCashflow);
    if (ok) {
      undo.offer({ kind: "deleted", action: { type: "expenseDelete", previous: expenseToInput(previous) } });
    }
  }

  async function deleteAllocation(kind: AllocationKind, id: number) {
    const rows = kind === "saving" ? cashflow?.savings : cashflow?.taxes;
    const previous = rows?.find((row) => row.id === id);
    const ok = await mutate(
      (client) => (kind === "saving" ? client.deleteSaving(id) : client.deleteTax(id)),
      reloadCashflow,
    );
    if (ok && previous) {
      undo.offer({
        kind: "deleted",
        action: { type: "allocationDelete", kind, previous: allocationToInput(previous) },
      });
    }
  }

  /** Create a category from inside the entry editor. Resolves to `null` when that failed. */
  async function createCategory(
    kind: CashflowCategoryKind,
    name: string,
    color: string,
  ): Promise<CashflowCategory | null> {
    const client = clientRef.current;
    if (!client) {
      return null;
    }
    try {
      const created = await client.createCashflowCategory({ kind, name, color });
      await showChange(reloadCashflow);
      return created;
    } catch (err) {
      notices.showFailure(err);
      return null;
    }
  }

  return {
    entry,
    editEntry: setEntry,
    closeEntry,
    categoriesOpen,
    categoryKind,
    manageCategories,
    closeCategories: () => setCategoriesOpen(false),
    pending,
    change,
    saveIncome,
    saveExpense,
    saveAllocation,
    deleteExpense,
    deleteAllocation,
    createCategory,
  };
}
