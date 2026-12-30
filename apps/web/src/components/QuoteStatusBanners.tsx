import { useI18n } from "../i18n";
import { shouldShowUnpricedBanner, type RefreshBanner } from "../refreshNotice";
import type { RefreshReport } from "../types";

export function QuoteStatusBanners({
  refresh,
  unpricedCount,
  onDismissRefresh,
}: {
  refresh: { banner: RefreshBanner; report: RefreshReport } | null;
  unpricedCount: number;
  onDismissRefresh: () => void;
}) {
  const showUnpriced = shouldShowUnpricedBanner(unpricedCount, refresh?.banner ?? null);
  if (!refresh && !showUnpriced) {
    return null;
  }
  return (
    <>
      {refresh ? (
        <RefreshStatusBanner banner={refresh.banner} report={refresh.report} onDismiss={onDismissRefresh} />
      ) : null}
      {showUnpriced ? <UnpricedPositionsBanner count={unpricedCount} /> : null}
    </>
  );
}

function RefreshStatusBanner({
  banner,
  report,
  onDismiss,
}: {
  banner: RefreshBanner;
  report: RefreshReport;
  onDismiss: () => void;
}) {
  const { t } = useI18n();
  const missing = banner.missing.join(", ");
  if (banner.kind === "success") {
    return (
      <DismissibleBanner tone="success" onDismiss={onDismiss}>
        {t("market.refreshed")}
      </DismissibleBanner>
    );
  }
  if (banner.kind === "partial") {
    return (
      <DismissibleBanner tone="warning" onDismiss={onDismiss}>
        {banner.missing.length > 0
          ? t("market.refreshedPartial", {
              updated: String(banner.updated),
              requested: String(banner.requested),
              missing,
            })
          : t("market.refreshedPartialFx", {
              error: report.fxError ?? t("market.refreshedFailedFx"),
            })}
      </DismissibleBanner>
    );
  }
  return (
    <DismissibleBanner tone="error" role="alert" onDismiss={onDismiss}>
      {banner.missing.length > 0 ? t("market.refreshedFailed", { missing }) : t("market.refreshedFailedFx")}
    </DismissibleBanner>
  );
}

function UnpricedPositionsBanner({ count }: { count: number }) {
  const { t } = useI18n();
  return (
    <p role="status" className="rounded-xl bg-gold-soft px-3 py-2 text-sm text-gold">
      {count === 1
        ? t("holdings.unpricedOne", { count: String(count) })
        : t("holdings.unpricedMany", { count: String(count) })}
    </p>
  );
}

function DismissibleBanner({
  tone,
  role = "status",
  onDismiss,
  children,
}: {
  tone: "success" | "warning" | "error";
  role?: "status" | "alert";
  onDismiss: () => void;
  children: string;
}) {
  const { t } = useI18n();
  const toneClass =
    tone === "success"
      ? "bg-pine-soft text-pine"
      : tone === "warning"
        ? "bg-gold-soft text-gold"
        : "bg-clay-soft text-clay";
  return (
    <div role={role} className={`flex items-start gap-2 rounded-xl px-3 py-2 text-sm ${toneClass}`}>
      <p className="min-w-0 flex-1">{children}</p>
      <button
        type="button"
        onClick={onDismiss}
        aria-label={t("common.dismiss")}
        className="inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-lg font-semibold opacity-80 hover:opacity-100"
      >
        ×
      </button>
    </div>
  );
}
