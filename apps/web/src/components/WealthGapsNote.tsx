import { useI18n } from "../i18n";
import { formatDate } from "../i18n/format";
import type { WealthGap, WealthPoint } from "../types";

const SHOWN_GAPS = 4;

/** Explains the dashed part of a wealth chart and names the amounts it lacks. */
export function WealthGapsNote({ points, gaps }: { points: WealthPoint[]; gaps: WealthGap[] }) {
  const { t, locale } = useI18n();
  const from = points[0]?.snapshotDate;
  if (from === undefined || points.every((point) => point.complete !== false)) {
    return null;
  }
  const missing = gaps.filter((gap) => gap.knownFrom > from);
  const names = missing.slice(0, SHOWN_GAPS).map((gap) =>
    t("wealthGaps.item", {
      name: gap.name ?? t(gap.kind === "crypto" ? "wealthGaps.crypto" : "wealthGaps.property"),
      date: formatDate(locale, gap.knownFrom),
    }),
  );
  if (missing.length > SHOWN_GAPS) {
    names.push(t("wealthGaps.more", { count: String(missing.length - SHOWN_GAPS) }));
  }
  return (
    <p className="mt-3 text-xs text-muted">
      {t("wealthGaps.dashed")} {t("wealthGaps.missing", { list: names.join(", ") })}{" "}
      {missing.some((gap) => gap.kind === "account") ? t("wealthGaps.fix") : null}
    </p>
  );
}
