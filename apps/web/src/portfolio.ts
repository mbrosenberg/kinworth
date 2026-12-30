import { addDecimal, subtractDecimal } from "./decimal";
import {
  type AccountSnapshot,
  type CryptoRow,
  type Dashboard,
  type ManualRow,
  type PositionKind,
  type PositionQuery,
} from "./types";

export type AssetKind = PositionKind;

export interface AssetRow {
  id: string;
  kind: AssetKind;
  name: string;
  instrument: string;
  accountKey: string;
  currency: string;
  quantity: string;
  costBasis: string | null;
  marketValue: string | null;
  unrealizedPnl: string | null;
  missingPrice: boolean;
  missingFx: boolean;
  closed: boolean;
}

export function portfolioWeight(value: string | null, total: string | null): string | null {
  if (value === null || total === null || total === "0") {
    return null;
  }
  return ratioPercent(value, total);
}

export function returnPercent(pnl: string | null, cost: string | null): string | null {
  if (pnl === null || cost === null || cost === "0") {
    return null;
  }
  return ratioPercent(pnl, cost);
}

/** Sum valued amounts and ignore missing ones. `None` only when every value is missing. */
export function sumValued(values: Array<string | null>): string | null {
  let total = "0";
  let valued = false;
  let missing = false;
  for (const value of values) {
    if (value === null) {
      missing = true;
      continue;
    }
    valued = true;
    total = addDecimal(total, value);
  }
  if (!valued && missing) {
    return null;
  }
  return total;
}

function ratioPercent(part: string, whole: string): string {
  const scale = 6;
  const numerator = toScaled(part, scale) * 100n * 10n ** BigInt(scale);
  const denominator = toScaled(whole, scale);
  if (denominator === 0n) {
    return "0";
  }
  return fromScaled(numerator / denominator, scale);
}

function toScaled(value: string, scale: number): bigint {
  const negative = value.startsWith("-");
  const unsigned = negative ? value.slice(1) : value;
  const [whole, fraction = ""] = unsigned.split(".");
  const digits = `${whole}${fraction.padEnd(scale, "0").slice(0, scale)}`.replace(/^0+(?=\d)/, "") || "0";
  const scaled = BigInt(digits);
  return negative ? -scaled : scaled;
}

function fromScaled(value: bigint, scale: number): string {
  const negative = value < 0n;
  let digits = (negative ? -value : value).toString();
  digits = digits.padStart(scale + 1, "0");
  const whole = digits.slice(0, -scale).replace(/^0+(?=\d)/, "") || "0";
  const fraction = digits.slice(-scale).replace(/0+$/, "");
  const body = fraction.length > 0 ? `${whole}.${fraction}` : whole;
  return negative && body !== "0" ? `-${body}` : body;
}

/**
 * The crypto holding a position detail was opened for.
 *
 * A detail query carries the holding id. The symbol is not enough to find the
 * row: several wallets can hold the same coin.
 */
export function cryptoRowForQuery(crypto: CryptoRow[], query: PositionQuery | null): CryptoRow | undefined {
  if (query === null || query.kind !== "crypto") {
    return undefined;
  }
  const id = Number(query.instrument);
  return crypto.find((row) => row.id === id);
}

/**
 * Keep only the holdings that belong to one family member and recompute totals.
 * Every account has one owner, including a crypto wallet, so accounts are kept or dropped whole.
 */
export function filterDashboardForOwner(dashboard: Dashboard, ownerId: number): Dashboard {
  const accounts = dashboard.accounts.filter((account) => account.ownerId === ownerId);
  const holdings = dashboard.holdings.filter((row) => row.ownerId === ownerId);
  const crypto = (dashboard.crypto ?? []).filter((row) => row.ownerId === ownerId);
  const manuals = (dashboard.manuals ?? []).filter((row) => row.ownerId === ownerId);
  const headline = headlineForOwner(dashboard.headline, accounts, holdings, crypto, manuals);
  const unpricedOpenCount =
    holdings.filter((row) => !row.closed && row.missingPrice).length +
    crypto.filter((row) => row.missingPrice).length;
  return {
    ...dashboard,
    headline,
    accounts,
    holdings,
    crypto,
    manuals,
    owners: dashboard.owners.filter((owner) => owner.ownerId === ownerId),
    unpricedOpenCount,
    unpricedPositionCount: unpricedOpenCount,
    missingPriceCount: unpricedOpenCount,
  };
}

function headlineForOwner(
  base: Dashboard["headline"],
  accounts: AccountSnapshot[],
  holdings: Dashboard["holdings"],
  crypto: Dashboard["crypto"],
  manuals: Dashboard["manuals"],
): Dashboard["headline"] {
  const cashTotal = sumValued(
    accounts.filter((account) => account.kind !== "crypto").map((account) => account.cashTotalBase),
  );
  const market = sumValued([
    ...holdings.filter((row) => !row.closed).map((row) => row.marketValue),
    ...crypto.map((row) => row.marketValue),
  ]);
  const invested = sumValued([
    ...holdings.filter((row) => !row.closed).map((row) => row.costBasis),
    ...crypto.map((row) => row.costBasis),
  ]);
  const unrealized = sumValued([
    ...holdings.filter((row) => !row.closed).map((row) => row.unrealizedPnl),
    ...crypto.map((row) => row.unrealizedPnl),
  ]);
  const manualAssets = sumValued(manuals.filter((row) => !row.isLiability).map((row) => row.amountBase));
  const liabilities = sumValued(manuals.filter((row) => row.isLiability).map((row) => row.amountBase));
  const assets = sumValued([market, cashTotal, manualAssets]);
  const portfolioValue = netWorth(assets, manuals);
  return {
    ...base,
    cashBalanceChf: cashTotal ?? "0",
    investedCost: invested,
    cashPlusCost: cashTotal === null || invested === null ? null : addDecimal(cashTotal, invested),
    marketValue: market,
    unrealizedPnl: unrealized,
    portfolioValue,
    transactionCount: accounts.reduce((sum, account) => sum + account.transactionCount, 0),
    pricesComplete:
      holdings.every((row) => row.closed || !row.missingPrice) && crypto.every((row) => !row.missingPrice),
    figuresIncomplete: holdings.some((row) => row.figuresIncomplete),
    cashLines: [],
    cashTotalBase: cashTotal,
    missingFx:
      accounts.some((account) => account.cashLines.some((line) => line.missingFx)) ||
      manuals.some((row) => row.missingFx),
    manualAssetsTotal: manualAssets ?? "0",
    liabilitiesTotal: liabilities ?? "0",
  };
}

/** True when a liability has no base-currency value, for example because an FX rate is missing. */
export function hasUnvaluedLiability(manuals: ManualRow[]): boolean {
  return manuals.some((row) => row.isLiability && row.amountBase === null);
}

/**
 * Assets minus liabilities. Empty while any liability is unvalued: the
 * converted liabilities alone would leave that debt out and overstate net worth.
 */
export function netWorth(assets: string | null, manuals: ManualRow[]): string | null {
  if (assets === null || hasUnvaluedLiability(manuals)) {
    return null;
  }
  const liabilities = sumValued(manuals.filter((row) => row.isLiability).map((row) => row.amountBase));
  return liabilities === null ? null : subtractDecimal(assets, liabilities);
}
