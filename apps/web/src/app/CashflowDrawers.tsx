import {
  DEFAULT_EXPENSE_CATEGORIES,
  DEFAULT_SAVING_CATEGORIES,
  DEFAULT_TAX_CATEGORIES,
} from "../cashflowCategories";
import { CashflowCategoryManager } from "../components/CashflowCategoryManager";
import { CashflowEntryEditor } from "../components/CashflowEntryEditor";
import { Drawer } from "../components/Drawer";
import { useI18n, type MessageKey } from "../i18n";
import type { CashflowView } from "../types";
import type { CashflowEdits, CashflowEntry } from "./useCashflowEdits";

function entryTitle(entry: CashflowEntry | null): MessageKey {
  switch (entry?.kind) {
    case "income":
      return entry.memberId ? "cashflowEntry.editIncomeTitle" : "cashflowEntry.addIncomeTitle";
    case "saving":
      return entry.saving ? "cashflowEntry.editSavingTitle" : "cashflowEntry.addSavingTitle";
    case "tax":
      return entry.tax ? "cashflowEntry.editTaxTitle" : "cashflowEntry.addTaxTitle";
    default:
      return entry?.expense ? "cashflowEntry.editExpenseTitle" : "cashflowEntry.addExpenseTitle";
  }
}

/** The drawer for one cash-flow entry and the one for the categories. */
export function CashflowDrawers({ cashflow, edits }: { cashflow: CashflowView | null; edits: CashflowEdits }) {
  const { t } = useI18n();
  const { entry } = edits;
  const categories = {
    expenseCategories: cashflow?.expenseCategories ?? DEFAULT_EXPENSE_CATEGORIES,
    savingCategories: cashflow?.savingCategories ?? DEFAULT_SAVING_CATEGORIES,
    taxCategories: cashflow?.taxCategories ?? DEFAULT_TAX_CATEGORIES,
  };

  /** Delete the entry in the drawer. A new entry has nothing to delete. */
  function deleteAndClose<T>(item: T | undefined, remove: (item: T) => void) {
    if (!item) {
      return undefined;
    }
    return () => {
      remove(item);
      edits.closeEntry();
    };
  }

  return (
    <>
      <Drawer title={t(entryTitle(entry))} open={entry !== null} onClose={edits.closeEntry}>
        {cashflow && entry ? (
          <CashflowEntryEditor
            key={`${entry.kind}-${entry.expense?.id ?? entry.saving?.id ?? entry.tax?.id ?? entry.memberId ?? "new"}`}
            members={cashflow.members}
            kind={entry.kind}
            expense={entry.expense ?? null}
            saving={entry.saving}
            tax={entry.tax}
            incomes={cashflow.incomes}
            {...categories}
            pending={edits.pending}
            initialIncomeMemberId={entry.memberId}
            onKindChange={(kind) => edits.editEntry({ ...entry, kind })}
            onCancel={edits.closeEntry}
            onSaveExpense={(input) => void edits.saveExpense(entry.expense, input)}
            onSaveSaving={(input) => void edits.saveAllocation("saving", entry.saving, input)}
            onSaveTax={(input) => void edits.saveAllocation("tax", entry.tax, input)}
            onSaveIncome={(memberId, input) => void edits.saveIncome(memberId, input)}
            onCreateCategory={edits.createCategory}
            onDeleteExpense={deleteAndClose(entry.expense, (expense) => void edits.deleteExpense(expense))}
            onDeleteSaving={deleteAndClose(entry.saving, ({ id }) => void edits.deleteAllocation("saving", id))}
            onDeleteTax={deleteAndClose(entry.tax, ({ id }) => void edits.deleteAllocation("tax", id))}
          />
        ) : null}
      </Drawer>
      <Drawer title={t("cashflowCategories.title")} open={edits.categoriesOpen} onClose={edits.closeCategories}>
        {cashflow ? (
          <CashflowCategoryManager
            key={edits.categoryKind}
            {...categories}
            pending={edits.pending}
            initialKind={edits.categoryKind}
            onCreate={(kind, name, color) => {
              void edits.change((client) => client.createCashflowCategory({ kind, name, color }));
            }}
            onUpdate={(slug, name, color) => {
              void edits.change((client) => client.updateCashflowCategory(slug, { name, color }));
            }}
            onDelete={(slug, reassignTo) => {
              void edits.change((client) => client.deleteCashflowCategory(slug, reassignTo));
            }}
          />
        ) : null}
      </Drawer>
    </>
  );
}
