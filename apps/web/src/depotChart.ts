import { subtractDecimal } from "./decimal";
import type { DepotAccountOption, DepotHistory, DepotHistoryPoint, DepotHistoryQuery } from "./types";

export const DEPOT_RANGES = ["1M", "3M", "6M", "YTD", "1Y", "MAX"] as const;
export type DepotRangeKey = (typeof DEPOT_RANGES)[number];

const MONTHS_DE = ["Jan", "Feb", "Mär", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"];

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

export function chartScale(points: DepotHistoryPoint[]): { min: number; max: number; span: number } {
  const values = points.flatMap((point) => [Number(point.marketValueChf), Number(point.investedCapitalChf)]);
  const rawMin = values.length === 0 ? 0 : Math.min(...values);
  const rawMax = values.length === 0 ? 1 : Math.max(...values);
  const pad = Math.max((rawMax - rawMin) * 0.08, 1);
  let min = rawMin - pad;
  const max = rawMax + pad;
  if (rawMin >= 0) {
    min = Math.max(0, min);
  }
  return { min, max, span: max - min || 1 };
}

export function rangeSpansMultipleYears(points: { date: string }[]): boolean {
  if (points.length < 2) {
    return false;
  }
  return points[0].date.slice(0, 4) !== points[points.length - 1].date.slice(0, 4);
}

export function includeYearOnAxis(range: string, points: { date: string }[]): boolean {
  const normalized = normalizeDepotRange(range);
  return normalized === "1Y" || normalized === "MAX" || rangeSpansMultipleYears(points);
}

/** German axis label: `DD.MM.` inside one year, otherwise `Mär 23` / `21.12.25`. */
export function formatDepotAxisDate(isoDate: string, range: string, points: { date: string }[]): string {
  const [year, month, day] = isoDate.split("-").map(Number);
  if (!year || !month || !day) {
    return isoDate;
  }
  if (!includeYearOnAxis(range, points)) {
    return `${String(day).padStart(2, "0")}.${String(month).padStart(2, "0")}.`;
  }
  const shortYear = String(year).slice(-2);
  if (normalizeDepotRange(range) === "MAX" || rangeSpansMultipleYears(points)) {
    return `${MONTHS_DE[month - 1]} ${shortYear}`;
  }
  return `${String(day).padStart(2, "0")}.${String(month).padStart(2, "0")}.${shortYear}`;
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
