/** Figures of the investment analysis page that come from the current positions. */

import type { MessageKey } from "./i18n";
import type { AssetClass, Dashboard, InvestmentAnalysis, SecurityProfile } from "./types";

/** Every class in the order of the page, with the key of its name. */
export const CLASS_LABELS = {
  stocks_world: "analysis.classes.stocks_world",
  stocks_swiss: "analysis.classes.stocks_swiss",
  bonds: "analysis.classes.bonds",
  real_estate: "analysis.classes.real_estate",
  commodities: "analysis.classes.commodities",
  mixed: "analysis.classes.mixed",
  crypto: "analysis.classes.crypto",
} as const satisfies Record<AssetClass, MessageKey>;

export const ASSET_CLASSES = Object.keys(CLASS_LABELS) as AssetClass[];

export interface AllocationRow {
  assetClass: AssetClass;
  value: number;
  /** Between 0 and 1. */
  share: number;
  /** Between 0 and 1, or `null` without a target for the household. */
  target: number | null;
  /** Amount missing to the target. Negative when there is too much. */
  toTarget: number | null;
}

export interface CurrencyShare {
  currency: string;
  share: number;
}

export interface HeldSecurity {
  isin: string;
  name: string;
  value: number | null;
  profile: SecurityProfile;
}

export interface FundCosts {
  perYear: number;
  /** Average of the positions with known costs, in percent. */
  averagePct: number;
  /** Securities without known costs. */
  unknown: number;
}

export interface Allocation {
  /** Currency of every amount. */
  currency: string;
  total: number;
  rows: AllocationRow[];
  currencies: CurrencyShare[];
  securities: HeldSecurity[];
  costs: FundCosts;
  /** Open positions without a value. No figure contains them. */
  unpriced: number;
}

/** Split the open positions of `dashboard`, which already belongs to the chosen person. */
export function allocationOf(
  dashboard: Dashboard,
  { securities: profiles, targets }: Pick<InvestmentAnalysis, "securities" | "targets">,
): Allocation {
  const byIsin = new Map(profiles.map((profile) => [profile.isin, profile]));
  const profileOf = (isin: string): SecurityProfile =>
    byIsin.get(isin) ?? { isin, assetClass: "stocks_world", guessed: true, terPct: null };
  const securities = new Map<string, HeldSecurity>();
  const positions: Array<{ assetClass: AssetClass; currency: string; value: number }> = [];
  let unpriced = 0;

  const add = (assetClass: AssetClass, marketValue: string | null, currency: string | null) => {
    if (marketValue === null) {
      unpriced += 1;
      return;
    }
    positions.push({ assetClass, currency: currency ?? dashboard.headline.baseCurrency, value: Number(marketValue) });
  };
  for (const row of dashboard.holdings.filter((holding) => !holding.closed)) {
    const profile = profileOf(row.isin);
    add(profile.assetClass, row.marketValue, row.priceCurrency);
    const known = securities.get(row.isin);
    const value = row.marketValue === null ? null : Number(row.marketValue);
    securities.set(row.isin, {
      isin: row.isin,
      name: row.securityName,
      value: known?.value == null ? value : known.value + (value ?? 0),
      profile,
    });
  }
  for (const coin of dashboard.crypto) {
    add("crypto", coin.marketValue, coin.priceCurrency);
  }

  const total = positions.reduce((sum, position) => sum + position.value, 0);
  const share = (value: number) => (total > 0 ? value / total : 0);
  const goals = new Map(targets.map((target) => [target.assetClass, Number(target.pct) / 100]));
  const held = sumBy(positions, (position) => position.assetClass);
  return {
    currency: dashboard.headline.baseCurrency,
    total,
    rows: ASSET_CLASSES.filter((assetClass) => held.has(assetClass) || goals.has(assetClass)).map((assetClass) => {
      const value = held.get(assetClass) ?? 0;
      const target = goals.size === 0 ? null : (goals.get(assetClass) ?? 0);
      return {
        assetClass,
        value,
        share: share(value),
        target,
        toTarget: target === null ? null : target * total - value,
      };
    }),
    currencies: [...sumBy(positions, (position) => position.currency)]
      .map(([currency, value]) => ({ currency, share: share(value) }))
      .sort((left, right) => right.share - left.share),
    securities: [...securities.values()].sort((left, right) => (right.value ?? 0) - (left.value ?? 0)),
    costs: fundCosts([...securities.values()]),
    unpriced,
  };
}

function fundCosts(securities: HeldSecurity[]): FundCosts {
  const known = securities.filter((security) => security.profile.terPct !== null);
  const value = known.reduce((sum, security) => sum + (security.value ?? 0), 0);
  const perYear = known.reduce(
    (sum, security) => sum + ((security.value ?? 0) * Number(security.profile.terPct)) / 100,
    0,
  );
  return {
    perYear,
    averagePct: value > 0 ? (perYear / value) * 100 : 0,
    unknown: securities.length - known.length,
  };
}

function sumBy<P extends { value: number }, K>(positions: P[], key: (position: P) => K): Map<K, number> {
  const sums = new Map<K, number>();
  for (const position of positions) {
    sums.set(key(position), (sums.get(key(position)) ?? 0) + position.value);
  }
  return sums;
}
