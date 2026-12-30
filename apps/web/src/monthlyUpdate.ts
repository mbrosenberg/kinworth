import type { AccountSnapshot } from "./types";

/** One field of the monthly update: a cash balance, or the value of a pension account. */
export interface MonthlyRow {
  id: string;
  account: AccountSnapshot;
  kind: "cash" | "pillar2";
  currency: string;
  /** The stored amount, before the user types anything. */
  stored: string;
  /** Year of the stored pension value, if any. */
  storedYear?: number;
}

export type MonthlyEntry =
  | { kind: "cash"; accountKey: string; currency: string; amount: string }
  | { kind: "pillar2"; accountKey: string; year: number; valueChf: string };

/** Saves all entries. Resolves to false when something could not be saved. */
export type SaveMonthlyUpdate = (entries: MonthlyEntry[]) => Promise<boolean>;

/** The fields to fill in, with one field per currency an account holds. */
export function monthlyRows(accounts: AccountSnapshot[]): MonthlyRow[] {
  return accounts.flatMap((account): MonthlyRow[] => {
    if (account.category === "pillar2") {
      const year = account.latestPillar2Year ?? undefined;
      const entry = account.pillar2Entries?.find((item) => item.year === year);
      return [
        {
          id: account.key,
          account,
          kind: "pillar2",
          currency: "CHF",
          stored: entry?.valueChf ?? account.cashBalanceChf,
          storedYear: entry?.year,
        },
      ];
    }
    if (account.kind !== "cash" && (account.cashLines.length === 0 || account.kind === "broker")) {
      return [];
    }
    const lines = account.cashLines.length > 0 ? account.cashLines : [{ currency: "CHF", amount: "0" }];
    return lines.map((line) => ({
      id: `${account.key}:${line.currency}`,
      account,
      kind: "cash",
      currency: line.currency,
      stored: line.amount,
    }));
  });
}

/**
 * The entries to save. An untouched cash balance needs no write. An untouched
 * pension value is carried over when the current year has none yet.
 */
export function planMonthlyUpdate(rows: MonthlyRow[], drafts: Record<string, string>, year: number): MonthlyEntry[] {
  return rows.flatMap((row): MonthlyEntry[] => {
    const amount = (drafts[row.id] ?? row.stored).trim();
    const unchanged = amount === row.stored;
    if (amount === "" || (unchanged && (row.kind === "cash" || row.storedYear === year))) {
      return [];
    }
    return row.kind === "pillar2"
      ? [{ kind: "pillar2", accountKey: row.account.key, year, valueChf: amount }]
      : [{ kind: "cash", accountKey: row.account.key, currency: row.currency, amount }];
  });
}
