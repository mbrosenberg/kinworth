import type { CSSProperties, PointerEvent } from "react";

import { scrubIndex, type ChartGeometry } from "../historyChart";

/**
 * Pointer handlers that select the chart point under a mouse or a finger.
 *
 * Pointer events cover mouse, pen, and touch, so one set of handlers gives
 * desktop hover and iPhone scrubbing. `touch-action: pan-y` leaves vertical
 * page scrolling to the browser and hands horizontal drags to the chart.
 * A mouse that leaves the chart clears the selection. A lifted finger keeps
 * it, so the values stay readable after the touch ends.
 */
export function scrubHandlers(
  count: number,
  geometry: ChartGeometry,
  onSelect: (index: number | null) => void,
  positions?: number[],
): {
  style: CSSProperties;
  onPointerDown: (event: PointerEvent<SVGSVGElement>) => void;
  onPointerMove: (event: PointerEvent<SVGSVGElement>) => void;
  onPointerLeave: (event: PointerEvent<SVGSVGElement>) => void;
} {
  const select = (event: PointerEvent<SVGSVGElement>) => {
    onSelect(scrubIndex(event.clientX, event.currentTarget.getBoundingClientRect(), count, geometry, positions));
  };
  return {
    style: { touchAction: "pan-y" },
    onPointerDown: select,
    onPointerMove: select,
    onPointerLeave: (event) => {
      if (event.pointerType === "mouse") {
        onSelect(null);
      }
    },
  };
}
