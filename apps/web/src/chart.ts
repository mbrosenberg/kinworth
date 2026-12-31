/** Geometry shared by every chart of the dashboard. */

const DAY_MS = 86_400_000;

export interface ChartScale {
  min: number;
  max: number;
  span: number;
}

/**
 * Value range of a chart with some air above and below.
 *
 * The axis does not start at zero unless `fromZero` asks for it, which stacked
 * layers need to show true proportions. It never drops below zero while every
 * value is positive.
 */
export function chartScale(values: number[], fromZero = false): ChartScale {
  const all = fromZero || values.length === 0 ? [0, ...values] : values;
  const low = all.reduce((left, right) => Math.min(left, right));
  const high = all.reduce((left, right) => Math.max(left, right));
  const air = Math.max((high - low) * 0.08, 1);
  const min = low >= 0 ? (fromZero ? 0 : Math.max(0, low - air)) : low - air;
  const max = high + air;
  return { min, max, span: max - min };
}

/** Position of each ISO date between 0 and 1. */
export function timePositions(dates: string[]): number[] {
  const days = dates.map(utcTime);
  const start = days[0] ?? 0;
  const span = (days.at(-1) ?? start) - start;
  return days.map((day) => (span > 0 ? (day - start) / span : 0));
}

/** Evenly spaced dates for the axis below a chart with a time scale. */
export function timeTicks(dates: string[], count: number): { date: string; position: number }[] {
  const first = dates[0];
  const last = dates.at(-1);
  if (first === undefined || last === undefined) {
    return [];
  }
  const start = utcTime(first);
  const days = daysBetween(first, last);
  const steps = Math.min(count - 1, days);
  if (steps < 1) {
    return [{ date: first, position: 0 }];
  }
  return Array.from({ length: steps + 1 }, (_, step) => {
    const offset = Math.round((days * step) / steps);
    return {
      date: new Date(start + offset * DAY_MS).toISOString().slice(0, 10),
      position: offset / days,
    };
  });
}

export function daysBetween(from: string, to: string): number {
  return Math.round((utcTime(to) - utcTime(from)) / DAY_MS);
}

/** Drawing width and the space left and right of the first and last point. */
export interface PlotWidth {
  width: number;
  left: number;
  right: number;
}

/** Index of the point nearest to a pointer, for mouse hover and touch. */
export function scrubIndex(
  clientX: number,
  bounds: { left: number; width: number },
  positions: number[],
  plot: PlotWidth,
): number {
  const inner = plot.width - plot.left - plot.right;
  if (positions.length <= 1 || bounds.width <= 0 || inner <= 0) {
    return 0;
  }
  const x = ((clientX - bounds.left) / bounds.width) * plot.width;
  const target = (x - plot.left) / inner;
  const after = positions.findIndex((position) => position >= target);
  if (after <= 0) {
    return after === 0 ? 0 : positions.length - 1;
  }
  return target - positions[after - 1] <= positions[after] - target ? after - 1 : after;
}

type Axis = (value: number) => number;

/** SVG path through all values. */
export function linePath(values: Array<number | null>, xAt: Axis, yAt: Axis): string {
  return values
    .flatMap((value, index) => {
      if (value === null) {
        return [];
      }
      const start = index === 0 || values[index - 1] === null;
      return [`${start ? "M" : "L"}${xAt(index).toFixed(1)} ${yAt(value).toFixed(1)}`];
    })
    .join(" ");
}

/** Closed outline of the area between two curves over the same points. */
export function bandPath(lower: number[], upper: number[], xAt: Axis, yAt: Axis): string {
  const down = lower
    .map((value, index) => `L${xAt(index).toFixed(1)} ${yAt(value).toFixed(1)}`)
    .reverse()
    .join(" ");
  return `${linePath(upper, xAt, yAt)} ${down} Z`;
}

function utcTime(isoDate: string): number {
  const [year, month, day] = isoDate.split("-").map(Number);
  return Date.UTC(year, (month ?? 1) - 1, day ?? 1);
}
