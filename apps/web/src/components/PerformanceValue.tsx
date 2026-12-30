import { useI18n } from "../i18n";
import { formatPercent } from "../i18n/format";
import type { PositionKind } from "../types";

/**
 * Performance cell of a position row.
 *
 * A position whose cost basis is incomplete has no performance figure. It
 * names that reason in place of the plain dash used for cash and unpriced rows.
 */
export function PerformanceValue({
  kind,
  performance,
  figuresIncomplete,
}: {
  kind: PositionKind;
  performance: string | null;
  figuresIncomplete: boolean;
}) {
  const { t, locale } = useI18n();
  if (figuresIncomplete) {
    return (
      <span className="text-gold" title={t("holdings.partialHint")}>
        {t("holdings.partial")}
      </span>
    );
  }
  if (kind === "cash" || performance === null) {
    return <>{t("accountDrawer.notApplicable")}</>;
  }
  return <>{formatPercent(locale, performance)}</>;
}
