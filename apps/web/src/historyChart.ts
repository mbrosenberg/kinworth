import { addDecimal, subtractDecimal } from "./decimal";
import type { NetWorthSnapshot, WealthPoint } from "./types";

export type HistoryRange = "1m" | "3m" | "6m" | "ytd" | "1y" | "all";
export type HistoryMode = "pillars" | "total";

/**
 * The layers of the pillar chart. `other` is everything in net worth outside
 * the three pillars: property and other assets minus mortgages and debt. It
 * is negative when the debt is larger.
 */
export type PillarKey = "free" | "pillar3a" | "pillar2" | "other";

export type PillarBreakdown = Record<PillarKey, string>;

export function filterHistoryRange<T extends WealthPoint>(points: T[], range: HistoryRange): T[] {
  if (range === "all" || points.length === 0) {
    return points;
  }
  const last = points.at(-1);
  if (!last) {
    return points;
  }
  const end = parseDate(last.snapshotDate);
  const start =
    range === "ytd"
      ? new Date(Date.UTC(end.getUTCFullYear(), 0, 1))
      : range === "1y"
        ? shiftUtcMonths(end, -12)
        : shiftUtcMonths(end, range === "1m" ? -1 : range === "3m" ? -3 : -6);
  const cutoff = start.toISOString().slice(0, 10);
  return points.filter((point) => point.snapshotDate >= cutoff);
}

/**
 * Split one snapshot into chart layers that add up to its total net worth.
 *
 * A snapshot stores the three pillars and the total. The total also holds
 * property, other assets, and liabilities, so `other` is the remainder. Older
 * rows have no free-assets amount: there the total minus the pension pillars
 * is the free layer and nothing is left over. Using the total itself as the
 * free layer would count the pension pillars twice.
 */
export function pillarBreakdown(point: WealthPoint): PillarBreakdown {
  const pillar3a = point.pillar3a ?? "0";
  const pillar2 = point.pillar2 ?? "0";
  const pensions = addDecimal(pillar3a, pillar2);
  if (point.freeAssets == null) {
    return { free: subtractDecimal(point.totalNetWorth, pensions), pillar3a, pillar2, other: "0" };
  }
  const pillars = addDecimal(point.freeAssets, pensions);
  return {
    free: point.freeAssets,
    pillar3a,
    pillar2,
    other: subtractDecimal(point.totalNetWorth, pillars),
  };
}

export function pillarValue(point: WealthPoint, pillar: PillarKey): string {
  return pillarBreakdown(point)[pillar];
}

/** Lower and upper edge of each stacked pillar. */
export function pillarLayers(
  points: WealthPoint[],
): Record<"free" | "pillar3a" | "pillar2", { lower: number[]; upper: number[] }> {
  const parts = points.map(pillarBreakdown);
  const free = parts.map((part) => Number(part.free));
  const with3a = parts.map((part, index) => free[index] + Number(part.pillar3a));
  return {
    free: { lower: free.map(() => 0), upper: free },
    pillar3a: { lower: free, upper: with3a },
    pillar2: { lower: with3a, upper: with3a.map((value, index) => value + Number(parts[index].pillar2)) },
  };
}

/** True when a snapshot has value outside the three pillars. */
export function hasOtherLayer(points: WealthPoint[]): boolean {
  return points.some((point) => pillarValue(point, "other") !== "0");
}

export function withoutPillar2(point: WealthPoint): string {
  if (point.pillar2 == null) {
    return point.totalNetWorth;
  }
  return subtractDecimal(point.totalNetWorth, point.pillar2);
}

export function withoutPillar2And3a(point: WealthPoint): string {
  const without2 = withoutPillar2(point);
  if (point.pillar3a == null) {
    return without2;
  }
  return subtractDecimal(without2, point.pillar3a);
}

/**
 * Change between the first and the last complete point.
 *
 * A day with an unknown balance is too low, so starting from one would report
 * the balance as a gain.
 */
export function rangeDelta(points: WealthPoint[]): { amount: string; percent: string; from: string } | null {
  const known = points.filter((point) => point.complete !== false);
  if (known.length < 2) {
    return null;
  }
  const from = known[0].snapshotDate;
  const first = known[0].totalNetWorth;
  const last = known[known.length - 1].totalNetWorth;
  const amount = addDecimal(last, negate(first));
  const start = Number(first);
  if (!Number.isFinite(start) || start === 0) {
    return { amount, percent: "0", from };
  }
  const percent = ((Number(last) - start) / Math.abs(start)) * 100;
  return { amount, percent: percent.toFixed(1), from };
}

export function monthlyCheckins(points: NetWorthSnapshot[]): NetWorthSnapshot[] {
  return points.filter((point) => point.isMonthlyCheckin);
}

function negate(value: string): string {
  return value.startsWith("-") ? value.slice(1) : value === "0" ? "0" : `-${value}`;
}

function parseDate(isoDate: string): Date {
  const [year, month, day] = isoDate.split("-").map(Number);
  return new Date(Date.UTC(year, (month ?? 1) - 1, day ?? 1));
}

function shiftUtcMonths(date: Date, months: number): Date {
  const year = date.getUTCFullYear();
  const month = date.getUTCMonth() + months;
  const day = date.getUTCDate();
  const lastDay = new Date(Date.UTC(year, month + 1, 0)).getUTCDate();
  return new Date(Date.UTC(year, month, Math.min(day, lastDay)));
}
