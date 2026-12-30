import { subtractDecimal } from "./decimal";
import type { DepotAccountOption, DepotHistory, DepotHistoryPoint, DepotHistoryQuery } from "./types";

export const DEPOT_RANGES = ["1M", "3M", "6M", "YTD", "1Y", "MAX"] as const;
export type DepotRangeKey = (typeof DEPOT_RANGES)[number];

export function normalizeDepotRange(range: string | null | undefined): DepotRangeKey {
  const value = (range ?? "1Y").trim().toUpperCase();
  if (value === "1J") {
    return "1Y";
  }
  if (value === "ALL") {
    return "MAX";
  }
  return (DEPOT_RANGES as readonly string[]).includes(value) ? (value as DepotRangeKey) : "1Y";
}

export function depotFiltersMatch(
  depot: Pick<DepotHistory, "range" | "category" | "accountKey" | "ownerId"> | null,
  filters: DepotHistoryQuery,
): boolean {
  if (!depot) {
    return false;
  }
  if (normalizeDepotRange(depot.range) !== normalizeDepotRange(filters.range)) {
    return false;
  }
  const accountKey = filters.accountKey ?? null;
  if ((depot.accountKey ?? null) !== accountKey) {
    return false;
  }
  if (accountKey === null) {
    const category = filters.category && filters.category.length > 0 ? filters.category : "all";
    if ((depot.category || "all") !== category) {
      return false;
    }
  }
  if (filters.ownerId !== undefined && (depot.ownerId ?? null) !== (filters.ownerId ?? null)) {
    return false;
  }
  return true;
}

function formatPerformancePercent(value: number): string {
  return Number.isFinite(value) ? value.toFixed(1) : "0.0";
}

function gainVsInvested(point: DepotHistoryPoint): string {
  return subtractDecimal(point.marketValueChf, point.investedCapitalChf);
}

function percentOfInvested(amount: string, investedCapitalChf: string): string {
  const invested = Number(investedCapitalChf);
  if (!Number.isFinite(invested) || invested <= 0) {
    return "0.0";
  }
  return formatPerformancePercent((Number(amount) / invested) * 100);
}

/**
 * Period investment return that ignores deposits and withdrawals.
 * MAX is total gain versus invested capital. Sub-periods use the change in
 * cumulative gain and a Modified Dietz percentage when the opening market
 * value is positive.
 */
export function rangePerformance(
  points: DepotHistoryPoint[],
  range: string | null | undefined,
): { amount: string; percent: string } | null {
  if (points.length < 2) {
    return null;
  }
  const first = points[0];
  const last = points[points.length - 1];
  if (normalizeDepotRange(range) === "MAX") {
    const amount = gainVsInvested(last);
    return { amount, percent: percentOfInvested(amount, last.investedCapitalChf) };
  }

  const amount = subtractDecimal(gainVsInvested(last), gainVsInvested(first));
  const firstMarket = Number(first.marketValueChf);
  const netInflow = Number(last.investedCapitalChf) - Number(first.investedCapitalChf);
  if (Number.isFinite(firstMarket) && firstMarket > 0) {
    const capitalBase = firstMarket + 0.5 * netInflow;
    if (Number.isFinite(capitalBase) && capitalBase > 0) {
      return { amount, percent: formatPerformancePercent((Number(amount) / capitalBase) * 100) };
    }
  }
  return { amount, percent: percentOfInvested(amount, last.investedCapitalChf) };
}

export function depotNamesCollide(accounts: DepotAccountOption[], name: string): boolean {
  return accounts.filter((account) => account.name === name).length > 1;
}

export function depotPillLabel(
  account: DepotAccountOption,
  accounts: DepotAccountOption[],
  pillarLabel: (category: string) => string,
): string {
  const institution = account.institution?.trim() ?? "";
  const pillar = pillarLabel(account.category);
  const collide = depotNamesCollide(accounts, account.name);
  if (collide) {
    if (institution) {
      return `${institution} · ${account.name} (${pillar})`;
    }
    return `${account.name} (${pillar})`;
  }
  if (institution) {
    return `${institution} · ${account.name}`;
  }
  return account.name;
}

export function defaultHistorySeries(
  snapshotCount: number,
  hasDepotTransactions: boolean,
): "wealth" | "depots" {
  return snapshotCount < 2 && hasDepotTransactions ? "depots" : "wealth";
}

export function dashboardHasDepotTransactions(
  accounts: { kind: string; transactionCount: number }[],
): boolean {
  return accounts.some((account) => account.kind === "broker" && account.transactionCount > 0);
}
