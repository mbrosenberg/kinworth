import { subtractDecimal } from "./decimal";
import {
  hasUnvaluedLiability,
  portfolioWeight,
  returnPercent,
  sumValued,
  } from "./portfolio";
import {
  PILLAR_3A_ACCOUNT,
  type AccountSnapshot,
  type CryptoRow,
  type Dashboard,
  type HoldingRow,
  type ManualRow,
  type PositionKind,
  type PositionQuery,
} from "./types";

export type PillarId = "free" | "pillar3a" | "pillar2";
export type BucketId = "cash" | "investments";

export interface PillarAccountRow {
  id: string;
  accountKey: string;
  pillar: PillarId;
  bucket: BucketId;
  kind: "cash" | "broker" | "crypto" | "manual";
  name: string;
  institution?: string | null;
  category?: string;
  ownerId: number | null;
  value: string | null;
  cashValue: string | null;
  investedValue: string | null;
  costBasis: string | null;
  unrealizedPnl: string | null;
  manualId?: number;
  latestPillar2Year?: number | null;
}

export interface PillarGroup {
  id: PillarId;
  cash: PillarAccountRow[];
  investments: PillarAccountRow[];
  cashTotal: string | null;
  investedTotal: string | null;
  total: string | null;
}

export interface WealthTotals {
  freeAssets: string | null;
  pillar3a: string | null;
  pillar2: string | null;
  realEstateNet: string | null;
  totalWealth: string | null;
  withoutPillar2: string | null;
  withoutPillar2And3a: string | null;
  freeAvailable: string | null;
  tiedPension: string | null;
  /** A liability has no CHF value, which is why the net totals above are empty. */
  liabilityUnvalued: boolean;
}

export interface AccountPositionRow {
  id: string;
  kind: PositionKind;
  name: string;
  instrument: string;
  ticker: string | null;
  accountKey: string;
  quantity: string;
  price: string | null;
  priceCurrency: string | null;
  marketValue: string | null;
  costBasis: string | null;
  unrealizedPnl: string | null;
  missingPrice: boolean;
  missingFx: boolean;
  /** A fill had no CHF value, so the cost basis and the performance are unknown. */
  figuresIncomplete: boolean;
}

export interface OpenHoldingRow {
  id: string;
  kind: PositionKind;
  name: string;
  instrument: string;
  ticker: string | null;
  accountKey: string;
  accountName: string;
  ownerId: number | null;
  pillar: PillarId;
  quantity: string;
  price: string | null;
  priceCurrency: string | null;
  marketValue: string | null;
  costBasis: string | null;
  unrealizedPnl: string | null;
  missingPrice: boolean;
  missingFx: boolean;
  /** A fill had no CHF value, so the cost basis and the performance are unknown. */
  figuresIncomplete: boolean;
}

/** Pillar of an account. Bank accounts and depots follow their stored pillar alike. */
export function pillarForAccount(account: AccountSnapshot): PillarId {
  if (account.kind === "crypto") {
    return "free";
  }
  if (account.category === "pillar2") {
    return "pillar2";
  }
  if (account.category === "pillar3a" || account.key === PILLAR_3A_ACCOUNT) {
    return "pillar3a";
  }
  return "free";
}

export function groupPillars(dashboard: Dashboard): PillarGroup[] {
  const groups: Record<PillarId, PillarGroup> = {
    free: emptyGroup("free"),
    pillar3a: emptyGroup("pillar3a"),
    pillar2: emptyGroup("pillar2"),
  };

  for (const account of dashboard.accounts) {
    if (account.kind === "crypto") {
      groups.free.investments.push(cryptoWalletRow(account));
      continue;
    }
    const pillar = pillarForAccount(account);
    const cashValue = account.cashTotalBase;
    const investedValue = account.kind === "cash" ? "0" : account.marketValue;
    const showCash =
      account.kind === "cash" ||
      (cashValue !== null && cashValue !== "0") ||
      account.cashLines.length > 0;
    const showInvested = account.kind === "broker";
    if (showCash) {
      groups[pillar].cash.push({
        id: `cash-${account.key}`,
        accountKey: account.key,
        pillar,
        bucket: "cash",
        kind: account.kind === "cash" ? "cash" : "broker",
        name: account.name,
        institution: account.institution ?? null,
        category: account.category,
        ownerId: account.ownerId,
        value: cashValue,
        cashValue,
        investedValue,
        costBasis: cashValue,
        unrealizedPnl: "0",
        latestPillar2Year: account.latestPillar2Year ?? null,
      });
    }
    if (showInvested) {
      groups[pillar].investments.push({
        id: `invest-${account.key}`,
        accountKey: account.key,
        pillar,
        bucket: "investments",
        kind: "broker",
        name: account.name,
        institution: account.institution ?? null,
        category: account.category,
        ownerId: account.ownerId,
        value: investedValue,
        cashValue,
        investedValue,
        costBasis: account.investedCost,
        unrealizedPnl: account.unrealizedPnl,
      });
    }
  }

  for (const item of dashboard.manuals ?? []) {
    if (item.category !== "pillar2" || item.isLiability) {
      continue;
    }
    groups.pillar2.investments.push({
      id: `manual-${item.id}`,
      accountKey: `manual:${item.id}`,
      pillar: "pillar2",
      bucket: "investments",
      kind: "manual",
      name: item.name,
      institution: item.institution ?? null,
      category: "pillar2",
      ownerId: item.ownerId,
      value: item.amountBase,
      cashValue: "0",
      investedValue: item.amountBase,
      costBasis: item.amountBase,
      unrealizedPnl: "0",
      manualId: item.id,
    });
  }

  return (["free", "pillar3a", "pillar2"] as PillarId[]).map((id) => finalizeGroup(groups[id]));
}

/**
 * Headline totals for the wealth views.
 *
 * A pillar whose rows have no value at all is `null`, not zero, so the
 * interface shows it as unknown. Every total that subtracts liabilities is
 * `null` while one of them is unvalued, because the rest would leave that
 * debt out.
 */
export type WealthBucketId = "freeInvestments" | "pillar3a" | "pillar2" | "reserves" | "property";

export interface WealthBucket {
  id: WealthBucketId;
  value: string | null;
}

/** Overview rows on the wealth home: free depots, pensions, cash reserves, and property. */
export function wealthBuckets(dashboard: Dashboard, totals: WealthTotals = wealthTotals(dashboard)): WealthBucket[] {
  const groups = groupPillars(dashboard);
  const free = groups.find((group) => group.id === "free");
  return [
    { id: "freeInvestments", value: free?.investedTotal ?? null },
    { id: "pillar3a", value: totals.pillar3a },
    { id: "pillar2", value: totals.pillar2 },
    { id: "reserves", value: free?.cashTotal ?? null },
    { id: "property", value: totals.realEstateNet },
  ];
}

export function wealthTotals(dashboard: Dashboard): WealthTotals {
  const groups = groupPillars(dashboard);
  const pillarTotal = (id: PillarId): string | null =>
    groups.find((group) => group.id === id)?.total ?? null;
  const freeAssets = pillarTotal("free");
  const pillar3a = pillarTotal("pillar3a");
  const pillar2 = pillarTotal("pillar2");
  const manuals = dashboard.manuals ?? [];
  const debtUnknown = hasUnvaluedLiability(manuals);
  const realEstateNet = debtUnknown ? null : realEstateNetWorth(manuals);
  const totalWealth = debtUnknown ? null : sumValued([freeAssets, pillar3a, pillar2, realEstateNet]);
  const withoutPillar2 =
    totalWealth === null || pillar2 === null ? null : subtractDecimal(totalWealth, pillar2);
  const withoutPillar2And3a =
    withoutPillar2 === null || pillar3a === null ? null : subtractDecimal(withoutPillar2, pillar3a);
  const freeAvailable = debtUnknown ? null : sumValued([freeAssets, realEstateNet]);
  const tiedPension = sumValued([pillar3a, pillar2]);
  return {
    freeAssets,
    pillar3a,
    pillar2,
    realEstateNet,
    totalWealth,
    withoutPillar2,
    withoutPillar2And3a,
    freeAvailable,
    tiedPension,
    liabilityUnvalued: debtUnknown,
  };
}

export function realEstateItems(manuals: ManualRow[]): ManualRow[] {
  return manuals.filter(
    (item) =>
      item.category === "real_estate" ||
      item.category === "other_asset" ||
      item.category === "mortgage" ||
      item.category === "debt" ||
      item.isLiability,
  );
}

export function accountPositions(
  dashboard: Dashboard,
  row: PillarAccountRow,
): AccountPositionRow[] {
  if (row.kind === "crypto") {
    return (dashboard.crypto ?? [])
      .filter((holding) => holding.accountKey === row.accountKey)
      .map(cryptoPosition);
  }
  if (row.kind === "manual" && row.manualId !== undefined) {
    const item = (dashboard.manuals ?? []).find((manual) => manual.id === row.manualId);
    return item ? [manualPosition(item)] : [];
  }
  // Match the ledger account by its exact key. Display name, institution, and owner are ignored.
  const account = dashboard.accounts.find(
    (item) => item.key === row.accountKey && item.kind !== "crypto",
  );
  if (!account) {
    return [];
  }
  if (row.bucket === "cash" || row.kind === "cash" || account.kind === "cash") {
    return account.cashLines.map((line) => cashPosition(account.key, line));
  }
  if (account.kind !== "broker" || row.bucket !== "investments") {
    return [];
  }
  return dashboard.holdings
    .filter((holding) => holding.accountKey === account.key && !holding.closed)
    .map(securityPosition);
}

export function openHoldings(dashboard: Dashboard): OpenHoldingRow[] {
  const accounts = new Map(dashboard.accounts.map((account) => [account.key, account]));
  const securities = dashboard.holdings
    .filter((row) => !row.closed)
    .map((row) => {
      const account = accounts.get(row.accountKey);
      return {
        ...securityPosition(row),
        accountName: account?.name ?? row.accountKey,
        ownerId: row.ownerId ?? account?.ownerId ?? null,
        pillar: account ? pillarForAccount(account) : row.accountKey === PILLAR_3A_ACCOUNT ? "pillar3a" : "free",
      } satisfies OpenHoldingRow;
    });
  const crypto = (dashboard.crypto ?? []).map((row) => ({
    ...cryptoPosition(row),
    accountName: row.walletLabel,
    ownerId: row.ownerId,
    pillar: "free" as const,
  }));
  const cash = dashboard.accounts
    .filter((account) => account.kind !== "crypto")
    .flatMap((account) =>
      account.cashLines.map((line) => ({
        ...cashPosition(account.key, line),
        accountName: account.name,
        ownerId: account.ownerId,
        pillar: pillarForAccount(account),
      })),
    );
  const manuals = (dashboard.manuals ?? [])
    .filter((item) => item.category === "pillar2" && !item.isLiability)
    .map((item) => ({
      ...manualPosition(item),
      accountName: item.name,
      ownerId: item.ownerId,
      pillar: "pillar2" as const,
    }));
  return [...securities, ...crypto, ...cash, ...manuals];
}

/** The parts of a position row that address its detail view. */
export function positionQuery(row: OpenHoldingRow | AccountPositionRow): PositionQuery {
  return { kind: row.kind, accountKey: row.accountKey, instrument: row.instrument };
}

export function shareOf(part: string | null, whole: string | null): string | null {
  return portfolioWeight(part, whole);
}

export function performanceOf(pnl: string | null, cost: string | null): string | null {
  return returnPercent(pnl, cost);
}

export function accountTotalValue(row: PillarAccountRow): string | null {
  return row.value;
}

function emptyGroup(id: PillarId): PillarGroup {
  return { id, cash: [], investments: [], cashTotal: "0", investedTotal: "0", total: "0" };
}

function finalizeGroup(group: PillarGroup): PillarGroup {
  // Sum the rows themselves. Summing the two bucket totals would count an
  // empty bucket's zero as a value and turn an unvalued pillar into "0".
  const rows = [...group.cash, ...group.investments];
  return {
    ...group,
    cashTotal: sumValued(group.cash.map((row) => row.value)),
    investedTotal: sumValued(group.investments.map((row) => row.value)),
    total: sumValued(rows.map((row) => row.value)),
  };
}

/** A crypto wallet is one account row. Its value is the market value of its coins. */
function cryptoWalletRow(account: AccountSnapshot): PillarAccountRow {
  return {
    id: `crypto-${account.key}`,
    accountKey: account.key,
    pillar: "free",
    bucket: "investments",
    kind: "crypto",
    name: account.name,
    institution: account.institution ?? null,
    category: account.category ?? "free_assets",
    ownerId: account.ownerId,
    value: account.marketValue,
    cashValue: "0",
    investedValue: account.marketValue,
    costBasis: account.investedCost,
    unrealizedPnl: account.unrealizedPnl,
  };
}

function realEstateNetWorth(manuals: ManualRow[]): string | null {
  const items = realEstateItems(manuals);
  if (items.length === 0) {
    return "0";
  }
  return sumValued(items.map((item) => item.signedBase));
}

function securityPosition(row: HoldingRow): AccountPositionRow {
  return {
    id: `sec-${row.accountKey}-${row.isin}`,
    kind: "security",
    name: row.securityName,
    instrument: row.isin,
    ticker: null,
    accountKey: row.accountKey,
    quantity: row.shares,
    price: row.price,
    priceCurrency: row.priceCurrency,
    marketValue: row.marketValue,
    costBasis: row.costBasis,
    unrealizedPnl: row.unrealizedPnl,
    missingPrice: row.missingPrice,
    missingFx: row.missingFx,
    figuresIncomplete: row.figuresIncomplete,
  };
}

function cryptoPosition(row: CryptoRow): AccountPositionRow {
  return {
    id: `crypto-${row.id}`,
    kind: "crypto",
    name: row.name,
    instrument: String(row.id),
    ticker: row.symbol,
    accountKey: row.accountKey,
    quantity: row.quantity,
    price: row.price,
    priceCurrency: row.priceCurrency,
    marketValue: row.marketValue,
    costBasis: row.costBasis,
    unrealizedPnl: row.unrealizedPnl,
    missingPrice: row.missingPrice,
    missingFx: row.missingFx,
    figuresIncomplete: false,
  };
}

function cashPosition(
  accountKey: string,
  line: AccountSnapshot["cashLines"][number],
): AccountPositionRow {
  return {
    id: `cash-${accountKey}-${line.currency}`,
    kind: "cash",
    name: line.currency,
    instrument: line.currency,
    ticker: null,
    accountKey,
    quantity: line.amount,
    price: "1",
    priceCurrency: line.currency,
    marketValue: line.amountBase,
    costBasis: line.amountBase,
    unrealizedPnl: "0",
    missingPrice: false,
    missingFx: line.missingFx,
    figuresIncomplete: false,
  };
}

function manualPosition(item: ManualRow): AccountPositionRow {
  return {
    id: `manual-${item.id}`,
    kind: "manual",
    name: item.name,
    instrument: String(item.id),
    ticker: null,
    accountKey: `manual:${item.id}`,
    quantity: "1",
    price: item.amount,
    priceCurrency: item.currency,
    marketValue: item.signedBase,
    costBasis: item.amountBase,
    unrealizedPnl: "0",
    missingPrice: false,
    missingFx: item.missingFx,
    figuresIncomplete: false,
  };
}

