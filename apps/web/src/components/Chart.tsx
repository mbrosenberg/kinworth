import { useId, useLayoutEffect, useMemo, useRef, useState, type PointerEvent, type ReactNode } from "react";

import { bandPath, chartScale, linePath, scrubIndex, timePositions, timeTicks } from "../chart";
import { useI18n, type Locale } from "../i18n";
import { formatAmount, formatAxisDate } from "../i18n/format";

const MAIN_COLOR = "var(--color-pine)";
const TOP = 16;
const BOTTOM = 32;
const RIGHT = 28;
/** Average width of a digit in the axis labels. */
const DIGIT = 7;
/** Size until the element has been measured. */
const UNMEASURED = { width: 760, height: 280 };
/** One array for every render, so a default does not look like new data. */
const NONE: never[] = [];

export interface ChartLine {
  key: string;
  /** `null` leaves a gap. */
  values: Array<number | null>;
  color: string;
  dashed?: boolean;
}

export interface ChartBand {
  key: string;
  lower: number[];
  upper: number[];
  color: string;
}

export interface ChartTick {
  /** Between 0 and 1. */
  position: number;
  label: string;
}

export interface ChartReading {
  title: string;
  badge?: ReactNode;
  rows: { label: string; value: string }[];
}

export interface ChartLegendItem {
  label: string;
  color: string;
  kind: "line" | "dashed" | "area" | "mark";
}

/**
 * The one chart of the dashboard: a green line, its values below, and a legend.
 *
 * A mouse, pen, or finger selects a point, and the box below shows its values.
 * Without a selection it shows the latest point, so its height never changes.
 * A mouse that leaves the chart clears the selection. A lifted finger keeps
 * it, so the values stay readable after the touch ends.
 */
export function Chart({
  label,
  values,
  lines = NONE,
  bands = NONE,
  marks = NONE,
  positions,
  ticks,
  reading,
  legend = NONE,
  unit = "",
  compact = false,
}: {
  label: string;
  /** The main line. */
  values: number[];
  /** Further lines below the main one. */
  lines?: ChartLine[];
  /** Stacked layers. The axis then starts at zero. */
  bands?: ChartBand[];
  /** Indexes of points that get a ring. */
  marks?: number[];
  /** Horizontal place of each point, between 0 and 1. */
  positions: number[];
  ticks: ChartTick[];
  reading: (index: number) => ChartReading;
  legend?: ChartLegendItem[];
  /** Behind each number of the axis. */
  unit?: string;
  compact?: boolean;
}) {
  const { locale } = useI18n();
  const gradient = `chart-${useId().replace(/\W/g, "")}`;
  const frame = useRef<HTMLDivElement>(null);
  const [{ width, height }, setSize] = useState(UNMEASURED);
  const [hover, setHover] = useState<number | null>(null);
  const [shown, setShown] = useState("");
  const period = `${values.length} ${ticks.map((tick) => tick.label).join(" ")}`;
  if (shown !== period) {
    setShown(period);
    setHover(null);
  }

  // Drawn in real pixels, so text and lines have the same size on every page.
  useLayoutEffect(() => {
    const element = frame.current;
    if (!element) {
      return;
    }
    const measure = () => {
      const next = { width: element.clientWidth, height: element.clientHeight };
      if (next.width > 0 && next.height > 0) {
        setSize((size) => (size.width === next.width && size.height === next.height ? size : next));
      }
    };
    measure();
    if (typeof ResizeObserver === "undefined") {
      return;
    }
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const { scale, left, xAt, yAt, grid } = useMemo(() => {
    const scale = chartScale(
      [...values, ...lines.flatMap((line) => line.values.filter((value) => value !== null)), ...bands.flatMap((band) => [...band.lower, ...band.upper])],
      bands.length > 0,
    );
    const grid = [scale.max, scale.min + scale.span / 2, scale.min].map((value) => ({
      value,
      text: formatAmount(locale, String(Math.round(value)), 0) + unit,
    }));
    const left = Math.max(...grid.map((line) => line.text.length)) * DIGIT + 12;
    const xAt = (index: number) => left + (positions[index] ?? 0) * (width - left - RIGHT);
    const yAt = (value: number) => TOP + ((scale.max - value) / scale.span) * (height - TOP - BOTTOM);
    return { scale, left, xAt, yAt, grid };
  }, [values, lines, bands, positions, unit, width, height, locale]);
  const active = hover !== null && hover < values.length ? hover : null;
  const current = reading(active ?? values.length - 1);

  // Everything but the selected point, so moving the pointer does not draw it again.
  const drawing = useMemo(
    () => (
      <>
        <defs>
          <linearGradient id={gradient} x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor={MAIN_COLOR} stopOpacity="0.28" />
            <stop offset="100%" stopColor={MAIN_COLOR} stopOpacity="0.02" />
          </linearGradient>
        </defs>
        {grid.map(({ value, text }) => (
          <g key={value}>
            <line x1={left} x2={width - RIGHT} y1={yAt(value)} y2={yAt(value)} stroke="var(--color-line)" strokeWidth="1" />
            <text x={0} y={yAt(value) + 4} fill="var(--color-muted)" fontSize="12">
              {text}
            </text>
          </g>
        ))}
        {bands.map((band) => (
          <path key={band.key} d={bandPath(band.lower, band.upper, xAt, yAt)} fill={band.color} opacity="0.35" />
        ))}
        {bands.length === 0 ? (
          <path d={bandPath(values.map(() => scale.min), values, xAt, yAt)} fill={`url(#${gradient})`} />
        ) : null}
        {lines.map((item) => (
          <path
            key={item.key}
            d={linePath(item.values, xAt, yAt)}
            fill="none"
            stroke={item.color}
            strokeWidth="1.6"
            strokeDasharray={item.dashed ? "6 4" : undefined}
            strokeLinejoin="round"
          />
        ))}
        <path
          d={linePath(values, xAt, yAt)}
          fill="none"
          stroke={MAIN_COLOR}
          strokeWidth="2.2"
          strokeLinejoin="round"
          strokeLinecap="round"
        />
        {marks.map((index) => (
          <circle
            key={index}
            cx={xAt(index)}
            cy={yAt(values[index])}
            r="3.5"
            fill="var(--color-card)"
            stroke={MAIN_COLOR}
            strokeWidth="1.8"
          />
        ))}
        {ticks.map((tick) => (
          <text
            key={tick.position}
            x={left + tick.position * (width - left - RIGHT)}
            y={height - 6}
            fill="var(--color-muted)"
            fontSize="12"
            textAnchor="middle"
          >
            {tick.label}
          </text>
        ))}
      </>
    ),
    [values, lines, bands, marks, ticks, gradient, scale, left, xAt, yAt, grid, width, height],
  );

  function select(event: PointerEvent<SVGSVGElement>) {
    const bounds = event.currentTarget.getBoundingClientRect();
    setHover(scrubIndex(event.clientX, bounds, positions, { width, left, right: RIGHT }));
  }

  return (
    <div className="mt-4 min-w-0">
      <div ref={frame} className={compact ? "h-44 sm:h-56" : "h-52 sm:h-72"}>
        <svg
          viewBox={`0 0 ${width} ${height}`}
          preserveAspectRatio="none"
          className="block h-full w-full"
          role="img"
          aria-label={label}
          data-chart-min={String(scale.min)}
          // Vertical page scrolling stays with the browser.
          style={{ touchAction: "pan-y" }}
          onPointerDown={select}
          onPointerMove={select}
          onPointerLeave={(event) => {
            if (event.pointerType === "mouse") {
              setHover(null);
            }
          }}
        >
          {drawing}
          {active !== null ? (
            <circle
              cx={xAt(active)}
              cy={yAt(values[active])}
              r="5"
              fill={MAIN_COLOR}
              stroke="var(--color-card)"
              strokeWidth="2"
            />
          ) : null}
        </svg>
      </div>
      <div className="mt-2 rounded-xl border border-line bg-card/95 px-3 py-2 text-sm" data-chart-reading="">
        <p className="flex h-6 items-center gap-2 font-semibold">
          {current.title}
          {current.badge}
        </p>
        {current.rows.map((row) => (
          <p key={row.label}>
            {row.label}: {row.value}
          </p>
        ))}
      </div>
      {legend.length > 0 ? (
        <div className="mt-3 flex flex-wrap items-center gap-3 text-xs text-muted">
          {legend.map((item) => (
            <span key={item.label} className="inline-flex items-center gap-1.5">
              <LegendSign item={item} />
              {item.label}
            </span>
          ))}
        </div>
      ) : null}
    </div>
  );
}

function LegendSign({ item }: { item: ChartLegendItem }) {
  switch (item.kind) {
    case "line":
      return <span className="h-0.5 w-4" style={{ background: item.color }} />;
    case "dashed":
      return <span className="h-0 w-4 border-t border-dashed" style={{ borderColor: item.color }} />;
    case "area":
      return <span className="h-2.5 w-2.5 rounded-sm" style={{ background: item.color, opacity: 0.6 }} />;
    case "mark":
      return <span className="h-2.5 w-2.5 rounded-full border-2 bg-card" style={{ borderColor: item.color }} />;
  }
}

/** Place of each date on a time scale, with the first, middle, and last one named below. */
export function dateAxis(locale: Locale, dates: string[]): { positions: number[]; ticks: ChartTick[] } {
  return {
    positions: timePositions(dates),
    ticks: timeTicks(dates, 3).map((tick) => ({
      position: tick.position,
      label: formatAxisDate(locale, tick.date, dates[0], dates[dates.length - 1]),
    })),
  };
}
