import type { RefreshReport } from "./types";

export type RefreshBannerKind = "success" | "partial" | "failed";

export interface RefreshBanner {
  kind: RefreshBannerKind;
  updated: number;
  requested: number;
  missing: string[];
  fxFailed: boolean;
}

function unique(values: string[]): string[] {
  return [...new Set(values.filter((value) => value.length > 0))];
}

/** Classify a refresh payload into a success, partial, or failed banner. */
export function classifyRefresh(report: RefreshReport): RefreshBanner {
  const updated =
    report.pricesUpdated + report.pricesSkipped + report.cryptoUpdated + report.cryptoSkipped;
  const failed = report.pricesFailed + report.cryptoFailed;
  const requested = updated + failed;
  const missing = unique([
    ...report.failedPrices.map((item) => item.instrument),
    ...report.failedCrypto.map((item) => item.instrument),
  ]);
  const fxFailed = report.fxFailed > 0 || report.fxOk === false;
  if (failed === 0 && !fxFailed) {
    return { kind: "success", updated, requested, missing, fxFailed };
  }
  if (updated === 0 && failed > 0) {
    return { kind: "failed", updated, requested, missing, fxFailed };
  }
  if (requested === 0 && fxFailed) {
    return { kind: "failed", updated, requested, missing, fxFailed };
  }
  return { kind: "partial", updated, requested, missing, fxFailed };
}

/** True when the refresh banner already names missing or failed prices. */
export function refreshReportsMissingPrices(banner: RefreshBanner | null): boolean {
  return banner !== null && banner.missing.length > 0;
}

/**
 * Persistent unpriced warning. Hidden while a refresh notice already
 * reports the missing prices, so the two banners never stack.
 */
export function shouldShowUnpricedBanner(
  unpricedCount: number,
  refreshBanner: RefreshBanner | null,
): boolean {
  return unpricedCount > 0 && !refreshReportsMissingPrices(refreshBanner);
}
