import type { LedgerClient } from "./api";
import type {
  CashflowView,
  Dashboard,
  DepotHistory,
  DepotHistoryQuery,
  HistoryStatus,
  NetWorthSnapshot,
  WealthHistory,
} from "./types";

export interface ReloadBundle {
  dashboard: Dashboard;
  history: NetWorthSnapshot[];
  wealth: WealthHistory;
  cashflow: CashflowView;
  historyStatus: HistoryStatus;
  /** `null` when the depot history was not asked for. */
  depotHistory: DepotHistory | null;
}

/** Fetches again what a change may have altered. */
export type Reload = () => Promise<void>;

export interface HistoryFetchMark {
  dashboard: Dashboard;
  person: number | null;
}

export interface DepotFetchMark {
  dashboard: Dashboard;
  person: number | null;
  filters: DepotHistoryQuery;
}

type ReloadClient = Pick<
  LedgerClient,
  "loadDashboard" | "listHistory" | "listWealthHistory" | "loadCashflow" | "historyStatus" | "listDepotHistory"
>;

/**
 * Load the independent dashboard slices together instead of one after another.
 *
 * The depot history is the slowest one. Pass `null` for its filters while no
 * view shows it.
 */
export async function fetchReloadBundle(
  client: ReloadClient,
  personFilter: number | null,
  depotFilters: DepotHistoryQuery | null,
): Promise<ReloadBundle> {
  const [dashboard, history, wealth, cashflow, historyStatus, depotHistory] = await Promise.all([
    client.loadDashboard(null),
    client.listHistory(personFilter),
    client.listWealthHistory(personFilter),
    client.loadCashflow(),
    client.historyStatus(),
    depotFilters === null ? null : client.listDepotHistory({ ...depotFilters, ownerId: personFilter }),
  ]);
  return { dashboard, history, wealth, cashflow, historyStatus, depotHistory };
}

/** True when this dashboard and person already have a matching history fetch. */
export function shouldReuseHistoryFetch(
  ready: HistoryFetchMark | null,
  dashboard: Dashboard,
  person: number | null,
): boolean {
  return ready !== null && ready.dashboard === dashboard && ready.person === person;
}

/** True when this dashboard, person, and depot query already have a matching fetch. */
export function shouldReuseDepotFetch(
  ready: DepotFetchMark | null,
  dashboard: Dashboard,
  person: number | null,
  filters: DepotHistoryQuery,
): boolean {
  return (
    ready !== null &&
    ready.dashboard === dashboard &&
    ready.person === person &&
    ready.filters.range === filters.range &&
    ready.filters.category === filters.category &&
    ready.filters.accountKey === filters.accountKey
  );
}
