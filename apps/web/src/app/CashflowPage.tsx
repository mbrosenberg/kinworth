import { CashflowBoard } from "../components/CashflowBoard";
import type { CashflowView } from "../types";
import type { CashflowEdits } from "./useCashflowEdits";

export function CashflowPage({
  cashflow,
  personFilter,
  edits,
}: {
  cashflow: CashflowView;
  personFilter: number | null;
  /** `null` for someone who may only read. */
  edits: CashflowEdits | null;
}) {
  if (!edits) {
    return <CashflowBoard cashflow={cashflow} personFilter={personFilter} />;
  }
  return (
    <CashflowBoard
      cashflow={cashflow}
      personFilter={personFilter}
      onEditIncome={(memberId) => edits.editEntry({ kind: "income", memberId })}
      onEditExpense={(expense) => edits.editEntry({ kind: "expense", expense })}
      onEditSaving={({ id }) => {
        // The person filter shows one share. The editor needs all of them.
        const saving = cashflow.savings?.find((row) => row.id === id);
        edits.editEntry({ kind: "saving", saving });
      }}
      onEditTax={({ id }) => {
        const tax = cashflow.taxes?.find((row) => row.id === id);
        edits.editEntry({ kind: "tax", tax });
      }}
      onDeleteExpense={(id) => {
        const expense = cashflow.expenses.find((row) => row.id === id);
        if (expense) {
          void edits.deleteExpense(expense);
        }
      }}
      onDeleteSaving={(id) => void edits.deleteAllocation("saving", id)}
      onDeleteTax={(id) => void edits.deleteAllocation("tax", id)}
      onAddIncome={() => edits.editEntry({ kind: "income" })}
      onAddExpense={() => edits.editEntry({ kind: "expense" })}
      onAddTax={() => edits.editEntry({ kind: "tax" })}
      onAddSaving={() => edits.editEntry({ kind: "saving" })}
      onManageCategories={edits.manageCategories}
    />
  );
}
