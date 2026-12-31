import type { LedgerClient } from "./api";
import { normalizeAmount } from "./components/hubFormat";
import type {
  AccountSnapshot,
  CashEntry,
  CryptoInput,
  CryptoRow,
  ManualItemInput,
  ManualRow,
  MemberIncomeInput,
  MemberIncomeView,
  RecurringExpenseInput,
  RecurringExpenseView,
  RecurringSavingInput,
  RecurringSavingView,
  SavingGoal,
  SavingGoalInput,
} from "./types";

export const UNDO_TIMEOUT_MS = 9000;

export type UndoKind = "saved" | "deleted";

/** Savings and taxes have the same shape. */
export type AllocationKind = "saving" | "tax";

export type UndoAction =
  | { type: "cash"; accountKey: string; currency: string; previousAmount: string }
  | { type: "cryptoUpdate"; id: number; previous: CryptoInput }
  | { type: "cryptoDelete"; previous: CryptoInput }
  | { type: "manualUpdate"; id: number; previous: ManualItemInput }
  | { type: "manualDelete"; previous: ManualItemInput }
  | { type: "income"; rows: Array<{ memberId: number; previous: MemberIncomeInput }> }
  | { type: "expenseUpdate"; id: number; previous: RecurringExpenseInput }
  | { type: "expenseDelete"; previous: RecurringExpenseInput }
  | { type: "allocationUpdate"; kind: AllocationKind; id: number; previous: RecurringSavingInput }
  | { type: "allocationDelete"; kind: AllocationKind; previous: RecurringSavingInput }
  | { type: "cashEntry"; accountKey: string; previous: CashEntry }
  | { type: "goalUpdate"; id: number; previous: SavingGoalInput }
  | { type: "goalDelete"; previous: SavingGoalInput }
  | { type: "pillar2Entry"; accountKey: string; year: number; previousChf: string };

export interface UndoOffer {
  kind: UndoKind;
  action: UndoAction;
}

type UndoClient = Pick<
  LedgerClient,
  | "setAccountCash"
  | "updateCrypto"
  | "createCrypto"
  | "updateManualItem"
  | "createManualItem"
  | "upsertMemberIncome"
  | "updateExpense"
  | "createExpense"
  | "updateSaving"
  | "createSaving"
  | "updateTax"
  | "createTax"
  | "saveCashEntry"
  | "upsertPillar2Entry"
  | "updateSavingGoal"
  | "createSavingGoal"
>;

export function isZeroAmount(raw: string): boolean {
  const normalized = normalizeAmount(raw);
  if (!normalized) {
    return false;
  }
  return /^-?0+(\.0+)?$/.test(normalized);
}

export function previousCashAmount(
  accounts: AccountSnapshot[],
  accountKey: string,
  currency: string,
): string {
  const code = currency.trim().toUpperCase();
  const account = accounts.find((row) => row.key === accountKey);
  const line = account?.cashLines.find((item) => item.currency === code);
  return line?.amount ?? "0";
}

export function cryptoToInput(row: CryptoRow): CryptoInput {
  return {
    symbol: row.symbol,
    name: row.name,
    quantity: row.quantity,
    avgBuyPrice: row.avgBuyPrice,
    costCurrency: row.costCurrency,
    accountKey: row.accountKey,
  };
}

export function manualToInput(row: ManualRow): ManualItemInput {
  return {
    name: row.name,
    category: row.category,
    isLiability: row.isLiability,
    amount: row.amount,
    currency: row.currency,
    ownerId: row.ownerId,
    notes: row.notes,
    institution: row.institution ?? null,
  };
}

export function incomeToInput(row: MemberIncomeView): MemberIncomeInput {
  return {
    monthlyGross: row.monthlyGross,
    monthlyNet: row.monthlyNet,
    monthlyAllowance: row.monthlyAllowance,
    salaryMonths: row.salaryMonths,
    annualBonusGross: row.annualBonusGross,
    annualBonusNet: row.annualBonusNet,
    currency: row.currency,
  };
}

export function expenseToInput(row: RecurringExpenseView): RecurringExpenseInput {
  return {
    name: row.name,
    category: row.category,
    amount: row.amount,
    currency: row.currency,
    frequency: row.frequency,
    ownerId: row.ownerId,
    notes: row.notes,
  };
}

export function allocationToInput(row: RecurringSavingView): RecurringSavingInput {
  return {
    name: row.name,
    category: row.category,
    amount: row.amount,
    currency: row.currency,
    frequency: row.frequency,
    ownerId: row.ownerId,
    notes: row.notes,
    splits: row.splits.map((split) => ({ memberId: split.memberId, amount: split.amount })),
  };
}

export function goalToInput({ id: _id, ...input }: SavingGoal): SavingGoalInput {
  return input;
}

export function incomeUndoRows(
  saved: Array<{ memberId: number; input: MemberIncomeInput }>,
  incomes: MemberIncomeView[],
): Array<{ memberId: number; previous: MemberIncomeInput }> {
  return saved.flatMap((row) => {
    const stored = incomes.find((income) => income.memberId === row.memberId);
    if (!stored) {
      return [];
    }
    return [{ memberId: row.memberId, previous: incomeToInput(stored) }];
  });
}

export async function restoreUndo(client: UndoClient, action: UndoAction): Promise<void> {
  switch (action.type) {
    case "cash":
      await client.setAccountCash(action.accountKey, action.currency, action.previousAmount);
      return;
    case "cryptoUpdate":
      await client.updateCrypto(action.id, action.previous);
      return;
    case "cryptoDelete":
      // Deleting a coin keeps its price. Writing it back would turn an
      // automatic quote into a manual price.
      await client.createCrypto(action.previous);
      return;
    case "manualUpdate":
      await client.updateManualItem(action.id, action.previous);
      return;
    case "manualDelete":
      await client.createManualItem(action.previous);
      return;
    case "income":
      for (const row of action.rows) {
        await client.upsertMemberIncome(row.memberId, row.previous);
      }
      return;
    case "expenseUpdate":
      await client.updateExpense(action.id, action.previous);
      return;
    case "expenseDelete":
      await client.createExpense(action.previous);
      return;
    case "allocationUpdate":
      await (action.kind === "saving"
        ? client.updateSaving(action.id, action.previous)
        : client.updateTax(action.id, action.previous));
      return;
    case "allocationDelete":
      await (action.kind === "saving" ? client.createSaving(action.previous) : client.createTax(action.previous));
      return;
    case "cashEntry":
      await client.saveCashEntry(action.accountKey, action.previous);
      return;
    case "goalUpdate":
      await client.updateSavingGoal(action.id, action.previous);
      return;
    case "goalDelete":
      await client.createSavingGoal(action.previous);
      return;
    case "pillar2Entry":
      await client.upsertPillar2Entry(action.accountKey, action.year, action.previousChf);
      return;
  }
}
