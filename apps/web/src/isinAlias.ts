import type { IsinAliasView } from "./types";

/** Normalize an ISIN the same way the ledger stores aliases. */
export function normalizeIsin(value: string): string {
  return value.trim().toUpperCase();
}

/** True when `value` is a 12-character ISIN. */
export function isValidIsin(value: string): boolean {
  return /^[A-Z0-9]{12}$/.test(normalizeIsin(value));
}

/** Aliases whose successor is the open position. */
export function incomingAliases(aliases: IsinAliasView[], instrument: string): IsinAliasView[] {
  const target = normalizeIsin(instrument);
  return aliases.filter((alias) => normalizeIsin(alias.toIsin) === target);
}

/** Other portfolio ISINs that can be chosen as a successor. */
export function successorChoices(isins: string[], current: string): string[] {
  const self = normalizeIsin(current);
  return [...new Set(isins.map(normalizeIsin).filter((isin) => isin !== self && isValidIsin(isin)))].sort();
}
