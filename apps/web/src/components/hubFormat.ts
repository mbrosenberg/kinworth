import { addDecimal } from "../decimal";
import type { AccountSnapshot } from "../types";

/** CHF value of one account as the hub shows it. `null` when nothing in it can be valued. */
export function accountValue(account: AccountSnapshot): string | null {
  if (account.kind === "cash") {
    return account.cashTotalBase;
  }
  if (account.kind === "crypto") {
    return account.marketValue;
  }
  if (account.marketValue === null && account.cashTotalBase === null) {
    return null;
  }
  return addDecimal(account.cashTotalBase ?? "0", account.marketValue ?? "0");
}

/** CHF per unit of each currency, read from cash lines the server already converted. */
export function fxRatesFromAccounts(accounts: AccountSnapshot[]): Record<string, number> {
  const rates: Record<string, number> = { CHF: 1 };
  for (const account of accounts) {
    for (const line of account.cashLines) {
      const amount = Number(line.amount);
      const base = line.amountBase === null ? Number.NaN : Number(line.amountBase);
      if (Number.isFinite(amount) && amount !== 0 && Number.isFinite(base)) {
        rates[line.currency] = base / amount;
      }
    }
  }
  return rates;
}

/** CHF preview of a typed amount. `null` when the amount or the rate is unknown. */
export function liveConversion(
  amount: string,
  currency: string,
  rates: Record<string, number>,
): string | null {
  const rate = rates[currency];
  const parsed = Number(normalizeAmount(amount));
  if (rate === undefined || !Number.isFinite(rate) || !isAmount(amount) || !Number.isFinite(parsed)) {
    return null;
  }
  return (parsed * rate).toFixed(2);
}

/** Prefill an edit input with the stored decimal, using the de-CH `.` separator. */
export function displayAmount(amount: string): string {
  return amount;
}

/** Turn typed input such as `1'500,50` into the decimal text the server stores. */
export function normalizeAmount(amount: string): string {
  const trimmed = amount.trim().replace(/['’\s]/g, "");
  return trimmed.includes(",") && !trimmed.includes(".") ? trimmed.replace(",", ".") : trimmed;
}

export function isAmount(raw: string): boolean {
  return /^-?\d+(\.\d+)?$/.test(normalizeAmount(raw));
}

export function isPositiveAmount(raw: string): boolean {
  return isAmount(raw) && Number(normalizeAmount(raw)) > 0;
}

export function isCurrencyCode(raw: string): boolean {
  return /^[A-Z]{3}$/.test(raw.trim().toUpperCase());
}
