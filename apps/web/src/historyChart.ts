import { addDecimal, subtractDecimal } from "./decimal";
import type { NetWorthSnapshot, WealthPoint } from "./types";

const DAY_MS = 86_400_000;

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

/** Highest value the chart has to show. Never below 1, so an empty book still has a scale. */
export function chartCeiling(points: WealthPoint[], mode: HistoryMode): number {
  return Math.max(...points.flatMap((point) => plottedValues(point, mode)), 1);
}

/** Lowest value the chart has to show. Zero unless a plotted value is negative. */
export function chartFloor(points: WealthPoint[], mode: HistoryMode): number {
  return Math.min(...points.flatMap((point) => plottedValues(point, mode)), 0);
}

function plottedValues(point: WealthPoint, mode: HistoryMode): number[] {
  if (mode === "pillars") {
    // The pillars stack above the total when the remainder is net debt.
    return [Number(point.totalNetWorth), pillarStackTop(point)];
  }
  return [Number(point.totalNetWorth), Number(withoutPillar2(point)), Number(withoutPillar2And3a(point))];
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

/** Top of the three stacked pillars, before the `other` layer. */
export function pillarStackTop(point: WealthPoint): number {
  const parts = pillarBreakdown(point);
  return Number(parts.free) + Number(parts.pillar3a) + Number(parts.pillar2);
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

/** Position of each point between 0 and 1, by calendar date. */
export function timePositions(points: { snapshotDate: string }[]): number[] {
  const days = points.map((point) => parseDate(point.snapshotDate).getTime());
  const start = days[0] ?? 0;
  const span = (days.at(-1) ?? start) - start;
  return days.map((day) => (span > 0 ? (day - start) / span : 0));
}

/** Evenly spaced dates for the axis below a chart with a time scale. */
export function timeTicks(points: { snapshotDate: string }[], count: number): { date: string; position: number }[] {
  const first = points[0];
  const last = points.at(-1);
  if (!first || !last) {
    return [];
  }
  const start = parseDate(first.snapshotDate).getTime();
  const days = Math.round((parseDate(last.snapshotDate).getTime() - start) / DAY_MS);
  const steps = Math.min(count - 1, days);
  if (steps < 1) {
    return [{ date: first.snapshotDate, position: 0 }];
  }
  return Array.from({ length: steps + 1 }, (_, step) => {
    const offset = Math.round((days * step) / steps);
    return {
      date: new Date(start + offset * DAY_MS).toISOString().slice(0, 10),
      position: offset / days,
    };
  });
}

/** Consecutive points that are all known or all partly unknown. */
export interface CompletenessRun {
  complete: boolean;
  /** Index of the first and last point. A run ends where the next one starts. */
  from: number;
  to: number;
}

export function completenessRuns(points: WealthPoint[]): CompletenessRun[] {
  const runs: CompletenessRun[] = [];
  points.forEach((point, index) => {
    const complete = point.complete !== false;
    const run = runs.at(-1);
    if (run) {
      run.to = index;
    }
    if (run?.complete !== complete) {
      runs.push({ complete, from: index, to: index });
    }
  });
  return runs;
}

/** SVG path through the points `from` to `to`. */
export function linePath(
  values: number[],
  xAt: (index: number) => number,
  yAt: (value: number) => number,
  from = 0,
  to = values.length - 1,
): string {
  return values
    .slice(from, to + 1)
    .map((value, offset) => `${offset === 0 ? "M" : "L"}${xAt(from + offset)} ${yAt(value)}`)
    .join(" ");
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

/** View box of a chart. The SVG keeps its aspect ratio and is centered in the element. */
export interface ChartGeometry {
  viewWidth: number;
  viewHeight: number;
  /** Horizontal padding between the view box edge and the first and last point. */
  padX: number;
}

/**
 * Index of the data point nearest to a pointer, for mouse hover and touch scrubbing.
 *
 * The pointer position is mapped back into the view box first, so the point
 * under the finger is the one selected even though the plot is padded and
 * letterboxed inside the element. `positions` places the points
 * on a time scale, see `timePositions`. Without it they are evenly spaced.
 */
export function scrubIndex(
  clientX: number,
  bounds: { left: number; width: number; height: number },
  count: number,
  geometry: ChartGeometry,
  positions?: number[],
): number {
  if (count <= 1) {
    return 0;
  }
  const { viewWidth, viewHeight, padX } = geometry;
  const scale = Math.min(bounds.width / viewWidth, bounds.height / viewHeight);
  const plotWidth = viewWidth - padX * 2;
  if (!Number.isFinite(scale) || scale <= 0 || plotWidth <= 0) {
    return 0;
  }
  const letterbox = (bounds.width - viewWidth * scale) / 2;
  const viewX = (clientX - bounds.left - letterbox) / scale;
  const position = (viewX - padX) / plotWidth;
  if (positions) {
    return nearestIndex(positions, position);
  }
  const index = Math.round(position * (count - 1));
  return Math.min(count - 1, Math.max(0, index));
}

/** Index of the sorted position closest to `target`. */
function nearestIndex(positions: number[], target: number): number {
  const after = positions.findIndex((position) => position >= target);
  if (after <= 0) {
    return after === 0 ? 0 : positions.length - 1;
  }
  return target - positions[after - 1] <= positions[after] - target ? after - 1 : after;
}
