import { useEffect, useRef, useState } from "react";

import {
  changePassword,
  loadClient,
  lockVault,
  login,
  logout,
  recoverVault,
  readFailure,
  retryOpenBaoUnlock,
  setupVault,
  type LedgerClient,
  type RuntimeMode,
  onSessionLost,
} from "./api";
import {
  fetchReloadBundle,
  type Reload,
  type ReloadBundle,
  shouldReuseDepotFetch,
  shouldReuseHistoryFetch,
  type DepotFetchMark,
  type HistoryFetchMark,
} from "./appReload";
import { AccountDrawer } from "./components/AccountDrawer";
import { BottomNav } from "./components/BottomNav";
import { CashflowBoard } from "./components/CashflowBoard";
import { CashflowCategoryManager } from "./components/CashflowCategoryManager";
import { CashflowEntryEditor, type CashflowEntryKind } from "./components/CashflowEntryEditor";
import { DEFAULT_EXPENSE_CATEGORIES, DEFAULT_SAVING_CATEGORIES, DEFAULT_TAX_CATEGORIES } from "./cashflowCategories";
import { Drawer } from "./components/Drawer";
import { EmptyState } from "./components/EmptyState";
import { Header, type DashboardView } from "./components/Header";
import { HistoryView } from "./components/HistoryView";
import { ManageHub } from "./components/ManageHub";
import { ManualItemsPanel } from "./components/ManualItemsPanel";
import { MonthlyUpdateCard } from "./components/MonthlyUpdateCard";
import { PillarDrilldown } from "./components/PillarDrilldown";
import { PositionsView } from "./components/PositionsView";
import { WealthHome } from "./components/WealthHome";
import { ImportNotice } from "./components/ImportNotice";
import { ImportPanel } from "./components/ImportPanel";
import { ChangePasswordCard } from "./components/ChangePasswordCard";
import { LoginCard } from "./components/LoginCard";
import { RecoverCard } from "./components/RecoverCard";
import { RecoveryKeyCard } from "./components/RecoveryKeyCard";
import { SettingsPage } from "./components/SettingsPage";
import { SetupCard } from "./components/SetupCard";
import { ManageDrawer } from "./components/ManageDrawer";
import { MortgageBoard } from "./components/MortgageBoard";
import { ProjectionBoard } from "./components/ProjectionBoard";
import { PositionDetail } from "./components/PositionDetail";
import { QuoteStatusBanners } from "./components/QuoteStatusBanners";
import { UndoToast } from "./components/UndoToast";
import { isErrorCode, useI18n, type MessageKey } from "./i18n";
import { consumeOidcError, oidcErrorKey } from "./oidcError";
import { probeHealth, type SessionUser, type VaultKeyMode, type VaultState } from "./runtime";
import { dashboardHasDepotTransactions, defaultHistorySeries } from "./depotChart";
import {
  groupPillars,
  positionQuery,
  wealthTotals,
  type PillarAccountRow,
  type WealthBucketId,
} from "./pillars";
import { monthlyCheckins } from "./historyChart";
import type { MonthlyEntry } from "./monthlyUpdate";
import {
  readInitialPersonFilter,
  sanitizePersonFilter,
  sanitizedPersonSearch,
  writeStoredPersonFilter,
} from "./personFilter";
import { cryptoRowForQuery, filterDashboardForOwner } from "./portfolio";
import { classifyRefresh, type RefreshBanner } from "./refreshNotice";
import {
  cryptoToInput,
  expenseToInput,
  incomeUndoRows,
  isZeroAmount,
  manualToInput,
  previousCashAmount,
  restoreUndo,
  type UndoOffer,
  allocationToInput,
  type AllocationKind,
} from "./undo";
import {
  FREE_ASSETS_ACCOUNT,
  type AccountInput,
  type AccountUpdate,
  type BrokerAccountKey,
  type CommandFailure,
  type CashflowView,
  type CryptoInput,
  type Dashboard,
  type DepotHistory,
  type DepotHistoryQuery,
  type ManualItemInput,
  type CashflowCategoryKind,
  type RecurringExpenseInput,
  type RecurringExpenseView,
  type RecurringSavingInput,
  type RecurringSavingView,
  type CashEntry,
  type RecurringTaxView,
  type HistoryStatus,
  type ImportPreview,
  type ImportReport,
  type NetWorthSnapshot,
  type WealthHistory,
  type IsinAliasView,
  type PositionDetail as Detail,
  type PositionQuery,
  type RefreshReport,
} from "./types";


type Notice =
  | { kind: "saved" }
  | { kind: "changed" }
  | { kind: "refreshed"; banner: RefreshBanner; report: RefreshReport }
  | { kind: "snapshot" }
  | { kind: "monthly" }
  | { kind: "historyImported"; imported: string; skipped: string }
  | { kind: "ticker" }
  | { kind: "price" }
  | { kind: "priceCleared" }
  | { kind: "alias" }
  | { kind: "imported"; report: ImportReport }
  | { kind: "undone" }
  | { kind: "error"; failure: CommandFailure };

/** What the cash-flow drawer edits. Without an item it creates one of `kind`. */
interface CashflowEntry {
  kind: CashflowEntryKind;
  expense?: RecurringExpenseView;
  saving?: RecurringSavingView;
  tax?: RecurringTaxView;
  memberId?: number;
}

/** One write to the ledger. */
interface LedgerChange {
  (client: LedgerClient): Promise<unknown>;
}

export function App() {
  const { t } = useI18n();
  const clientRef = useRef<LedgerClient | null>(null);
  const [preview, setPreview] = useState(false);
  const [mode, setMode] = useState<RuntimeMode>("unavailable");
  const [authRequired, setAuthRequired] = useState(false);
  const [authenticated, setAuthenticated] = useState(true);
  const [oidcEnabled, setOidcEnabled] = useState(false);
  const [oidcProviderName, setOidcProviderName] = useState<string | null>(null);
  const [sessionUser, setSessionUser] = useState<SessionUser | null>(null);
  const [vaultState, setVaultState] = useState<VaultState>("unlocked");
  const [vaultKeyMode, setVaultKeyMode] = useState<VaultKeyMode>("local_password");
  const [openbaoAvailable, setOpenbaoAvailable] = useState(false);
  const [hasExistingData, setHasExistingData] = useState(false);
  const [loginPending, setLoginPending] = useState(false);
  const [loginError, setLoginError] = useState<string | null>(null);
  const [setupError, setSetupError] = useState<string | null>(null);
  const [recoverOpen, setRecoverOpen] = useState(false);
  const [recoverError, setRecoverError] = useState<string | null>(null);
  const [recoveryKey, setRecoveryKey] = useState<string | null>(() => {
    if (typeof window === "undefined") {
      return null;
    }
    return window.sessionStorage.getItem("kinworth.recoveryKey");
  });
  const [changePasswordOpen, setChangePasswordOpen] = useState(false);
  const [changePasswordError, setChangePasswordError] = useState<string | null>(null);
  const [changePasswordPending, setChangePasswordPending] = useState(false);
  const [dashboard, setDashboard] = useState<Dashboard | null>(null);
  const [cashflow, setCashflow] = useState<CashflowView | null>(null);
  const [view, setView] = useState<DashboardView>("wealth");
  const [history, setHistory] = useState<NetWorthSnapshot[]>([]);
  const [wealth, setWealth] = useState<WealthHistory>({ points: [], gaps: [] });
  const [depotHistory, setDepotHistory] = useState<DepotHistory | null>(null);
  const [depotFilters, setDepotFilters] = useState<DepotHistoryQuery>({ range: "1Y", category: "all", accountKey: null });
  const [depotLoading, setDepotLoading] = useState(false);
  const [depotRefreshing, setDepotRefreshing] = useState(false);
  const depotRequestSeq = useRef(0);
  const [drawerDepot, setDrawerDepot] = useState<DepotHistory | null>(null);
  const [drawerDepotRange, setDrawerDepotRange] = useState("1Y");
  const [drawerDepotLoading, setDrawerDepotLoading] = useState(false);
  const [drawerDepotRefreshing, setDrawerDepotRefreshing] = useState(false);
  const drawerDepotSeq = useRef(0);
  const [historyStatus, setHistoryStatus] = useState<HistoryStatus | null>(null);
  const [pendingHistoryImport, setPendingHistoryImport] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [undoOffer, setUndoOffer] = useState<(UndoOffer & { id: number }) | null>(null);
  const [undoPending, setUndoPending] = useState(false);
  const [undoError, setUndoError] = useState(false);
  const undoSeq = useRef(0);
  const [pendingImport, setPendingImport] = useState(false);
  const [pendingRefresh, setPendingRefresh] = useState(false);
  const [pendingSnapshot, setPendingSnapshot] = useState(false);
  const [pendingTicker, setPendingTicker] = useState(false);
  const [pendingPrice, setPendingPrice] = useState(false);
  const [pendingAlias, setPendingAlias] = useState(false);
  const [aliases, setAliases] = useState<IsinAliasView[]>([]);
  const [importAccount, setImportAccount] = useState<BrokerAccountKey>(FREE_ASSETS_ACCOUNT);
  const [personFilter, setPersonFilter] = useState<number | null>(() => readInitialPersonFilter());
  const [manageHubOpen, setManageHubOpen] = useState(false);
  const [manageOpen, setManageOpen] = useState(false);
  const [wealthPane, setWealthPane] = useState<"home" | "positions" | "history" | "manuals" | WealthBucketId>("home");
  const [positionsAccountKey, setPositionsAccountKey] = useState<string | null>(null);
  const [expandedPositionId, setExpandedPositionId] = useState<string | null>(null);
  const [pendingManage, setPendingManage] = useState(false);
  const [manageFailure, setManageFailure] = useState<CommandFailure | null>(null);
  const [entry, setEntry] = useState<CashflowEntry | null>(null);
  const [assumptionsOpen, setAssumptionsOpen] = useState(false);
  const [categoriesOpen, setCategoriesOpen] = useState(false);
  const [categoryKind, setCategoryKind] = useState<CashflowCategoryKind>("expense");
  const [pendingCashflow, setPendingCashflow] = useState(false);
  const [importOpen, setImportOpen] = useState(false);
  const [pendingPreview, setPendingPreview] = useState(false);
  const [importPreview, setImportPreview] = useState<ImportPreview | null>(null);
  const [importFile, setImportFile] = useState<File | null>(null);
  const [detail, setDetail] = useState<Detail | null>(null);
  const [detailQuery, setDetailQuery] = useState<PositionQuery | null>(null);
  const [accountRow, setAccountRow] = useState<PillarAccountRow | null>(null);
  const [detailFromAccount, setDetailFromAccount] = useState(false);
  const [reloadToken, setReloadToken] = useState(0);
  const historyFetchReady = useRef<HistoryFetchMark | null>(null);
  const depotFetchReady = useRef<DepotFetchMark | null>(null);

  useEffect(() => {
    const oidcError = consumeOidcError();
    const oidcKey = oidcErrorKey(oidcError);
    if (oidcKey) {
      setLoginError(t(oidcKey));
    }
  }, [t]);

  // A session ends when it expires or the server restarts. Ask for a new
  // sign-in then, because every further request would fail.
  useEffect(
    () =>
      onSessionLost(() => {
        void probeHealth().then((health) => {
          if (!health || (health.state === "unlocked" && (health.authenticated || !health.authRequired))) {
            return;
          }
          setVaultState(health.state);
          setAuthenticated(health.authenticated);
          setAuthRequired(health.authRequired);
          setSessionUser(null);
          setDashboard(null);
          setNotice(null);
          setLoginError(t("auth.sessionEnded"));
          clientRef.current = null;
        });
      }),
    [t],
  );

  useEffect(() => {
    let cancelled = false;
    const existing = clientRef.current;
    const pending = existing
      ? Promise.resolve({
          client: existing,
          preview,
          mode,
          health:
            mode === "web"
              ? {
                  ok: true,
                  state: vaultState,
                  authRequired,
                  authenticated,
                  hasExistingData,
                  oidcEnabled,
                  oidcProviderName,
                  user: sessionUser,
                  vaultKeyMode,
                  openbaoAvailable,
                }
              : null,
        })
      : loadClient().then((loaded) => {
          clientRef.current = loaded.client;
          if (!cancelled) {
            setPreview(loaded.preview);
            setMode(loaded.mode);
            setAuthRequired(loaded.health?.authRequired === true);
            setAuthenticated(loaded.health ? loaded.health.authenticated : true);
            setVaultState(loaded.health?.state ?? "unlocked");
            setHasExistingData(loaded.health?.hasExistingData === true);
            setOidcEnabled(loaded.health?.oidcEnabled === true);
            setOidcProviderName(loaded.health?.oidcProviderName ?? null);
            setSessionUser(loaded.health?.user ?? null);
            setVaultKeyMode(loaded.health?.vaultKeyMode ?? "local_password");
            setOpenbaoAvailable(loaded.health?.openbaoAvailable === true);
          }
          return loaded;
        });
    pending
      .then(async (loaded) => {
        if (
          loaded.health &&
          (loaded.health.state !== "unlocked" || (loaded.health.authRequired && !loaded.health.authenticated))
        ) {
          return;
        }
        const bundle = await fetchReloadBundle(loaded.client, null, null);
        if (!cancelled) {
          showBundle(bundle, null, null);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setNotice({ kind: "error", failure: readFailure(err) });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [reloadToken]);

  const depotShown = view === "wealth" && wealthPane === "history";
  const ready = dashboard !== null && dashboard.scope === null;
  const activePersonFilter =
    dashboard === null ? personFilter : sanitizePersonFilter(personFilter, dashboard.familyMembers);
  const visibleDashboard =
    dashboard === null || activePersonFilter === null
      ? dashboard
      : filterDashboardForOwner(dashboard, activePersonFilter);

  useEffect(() => {
    if (dashboard === null) {
      return;
    }
    const brokers = dashboard.accounts.filter((account) => account.kind === "broker");
    if (brokers.length === 0) {
      return;
    }
    if (!brokers.some((account) => account.key === importAccount)) {
      setImportAccount(brokers[0].key);
    }
  }, [dashboard, importAccount]);

  useEffect(() => {
    if (dashboard === null) {
      return;
    }
    const next = sanitizePersonFilter(personFilter, dashboard.familyMembers);
    if (next !== personFilter) {
      setPersonFilter(next);
    }
    writeStoredPersonFilter(next);
    if (typeof window !== "undefined") {
      const nextSearch = sanitizedPersonSearch(window.location.search, next);
      if (nextSearch !== window.location.search) {
        window.history.replaceState(null, "", `${window.location.pathname}${nextSearch}${window.location.hash}`);
      }
    }
  }, [dashboard, personFilter]);

  function changePersonFilter(ownerId: number | null) {
    const next = dashboard === null ? ownerId : sanitizePersonFilter(ownerId, dashboard.familyMembers);
    setPersonFilter(next);
    writeStoredPersonFilter(next);
  }

  const pillars = visibleDashboard === null ? [] : groupPillars(visibleDashboard);
  const totals = visibleDashboard === null ? null : wealthTotals(visibleDashboard);

  useEffect(() => {
    if (accountRow === null || visibleDashboard === null) {
      return;
    }
    const next = pillars
      .flatMap((group) => [...group.cash, ...group.investments])
      .find((row) => row.id === accountRow.id);
    if (!next) {
      setAccountRow(null);
      setDetail(null);
      setDetailQuery(null);
      setDetailFromAccount(false);
      return;
    }
    if (
      next.value !== accountRow.value ||
      next.cashValue !== accountRow.cashValue ||
      next.investedValue !== accountRow.investedValue ||
      next.name !== accountRow.name
    ) {
      setAccountRow(next);
    }
  }, [accountRow, dashboard, activePersonFilter]);

  useEffect(() => {
    const client = clientRef.current;
    if (!client || dashboard === null) {
      return;
    }
    if (shouldReuseHistoryFetch(historyFetchReady.current, dashboard, activePersonFilter)) {
      return;
    }
    let cancelled = false;
    void Promise.all([client.listHistory(activePersonFilter), client.listWealthHistory(activePersonFilter)])
      .then(([points, daily]) => {
        if (!cancelled) {
          historyFetchReady.current = { dashboard, person: activePersonFilter };
          setHistory(points);
          setWealth(daily);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setNotice({ kind: "error", failure: readFailure(err) });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [activePersonFilter, dashboard]);

  useEffect(() => {
    setDepotFilters((current) => (current.accountKey === null ? current : { ...current, accountKey: null }));
  }, [activePersonFilter]);

  useEffect(() => {
    const client = clientRef.current;
    if (!client || dashboard === null || !depotShown) {
      return;
    }
    if (shouldReuseDepotFetch(depotFetchReady.current, dashboard, activePersonFilter, depotFilters)) {
      return;
    }
    const requestId = depotRequestSeq.current + 1;
    depotRequestSeq.current = requestId;
    const query = { ...depotFilters, ownerId: activePersonFilter };
    let cancelled = false;
    setDepotLoading(true);
    void client
      .listDepotHistory(query)
      .then((next) => {
        if (!cancelled && requestId === depotRequestSeq.current) {
          depotFetchReady.current = { dashboard, person: activePersonFilter, filters: depotFilters };
          setDepotHistory(next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled && requestId === depotRequestSeq.current) {
          setNotice({ kind: "error", failure: readFailure(err) });
        }
      })
      .finally(() => {
        if (!cancelled && requestId === depotRequestSeq.current) {
          setDepotLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [depotShown, activePersonFilter, dashboard, depotFilters]);

  useEffect(() => {
    setDrawerDepotRange("1Y");
    setDrawerDepot(null);
  }, [accountRow?.id]);

  useEffect(() => {
    const client = clientRef.current;
    if (!client || dashboard === null || accountRow === null || accountRow.kind !== "broker" || accountRow.bucket !== "investments") {
      return;
    }
    const requestId = drawerDepotSeq.current + 1;
    drawerDepotSeq.current = requestId;
    const query = {
      range: drawerDepotRange,
      category: "all",
      accountKey: accountRow.accountKey,
      ownerId: accountRow.ownerId,
    };
    let cancelled = false;
    setDrawerDepotLoading(true);
    void client
      .listDepotHistory(query)
      .then((next) => {
        if (!cancelled && requestId === drawerDepotSeq.current) {
          setDrawerDepot(next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled && requestId === drawerDepotSeq.current) {
          setNotice({ kind: "error", failure: readFailure(err) });
        }
      })
      .finally(() => {
        if (!cancelled && requestId === drawerDepotSeq.current) {
          setDrawerDepotLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [accountRow, dashboard, drawerDepotRange]);

  function showBundle(bundle: ReloadBundle, person: number | null, filters: DepotHistoryQuery | null) {
    historyFetchReady.current = { dashboard: bundle.dashboard, person };
    setDashboard(bundle.dashboard);
    setHistory(bundle.history);
    setWealth(bundle.wealth);
    setCashflow(bundle.cashflow);
    setHistoryStatus(bundle.historyStatus);
    if (filters !== null && bundle.depotHistory !== null) {
      depotFetchReady.current = { dashboard: bundle.dashboard, person, filters };
      setDepotHistory(bundle.depotHistory);
    }
  }

  /** Income, expenses, savings, taxes, and their categories change nothing else. */
  async function reloadCashflow() {
    const client = clientRef.current;
    if (client) {
      setCashflow(await client.loadCashflow());
    }
  }

  async function reload() {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    const filters = depotShown ? depotFilters : null;
    showBundle(await fetchReloadBundle(client, activePersonFilter, filters), activePersonFilter, filters);
  }

  function offerUndo(offer: UndoOffer) {
    undoSeq.current += 1;
    setUndoError(false);
    setUndoPending(false);
    setUndoOffer({ ...offer, id: undoSeq.current });
  }

  async function undoLastChange() {
    const client = clientRef.current;
    const offer = undoOffer;
    if (!client || !offer) {
      return;
    }
    setUndoPending(true);
    setUndoError(false);
    try {
      await restoreUndo(client, offer.action);
      await reload();
      setUndoOffer(null);
      setNotice({ kind: "undone" });
    } catch (err) {
      setUndoError(true);
      setNotice({ kind: "error", failure: readFailure(err) });
      try {
        await reload();
      } catch {
        // Keep the last loaded dashboard if the follow-up reload also fails.
      }
    } finally {
      setUndoPending(false);
    }
  }

  function savePillar2Entry(accountKey: string, year: number, valueChf: string) {
    return changeLedger((client) => client.upsertPillar2Entry(accountKey, year, valueChf));
  }

  async function deletePillar2Entry(accountKey: string, year: number) {
    const previous = dashboard?.accounts
      .find((account) => account.key === accountKey)
      ?.pillar2Entries?.find((entry) => entry.year === year);
    const ok = await changeLedger((client) => client.deletePillar2Entry(accountKey, year));
    if (ok && previous) {
      offerUndo({
        kind: "deleted",
        action: { type: "pillar2Entry", accountKey, year, previousChf: previous.valueChf },
      });
    }
  }

  async function deleteCashEntry(accountKey: string, entry: CashEntry) {
    const ok = await changeLedger((client) => client.deleteCashEntry(accountKey, entry.currency, entry.validFrom));
    if (ok) {
      offerUndo({ kind: "deleted", action: { type: "cashEntry", accountKey, previous: entry } });
    }
  }

  /** Run one ledger change, then show the reloaded book or the failure. */
  async function changeLedger(change: LedgerChange) {
    const client = clientRef.current;
    if (!client) {
      return false;
    }
    setPendingManage(true);
    try {
      await change(client);
      await reload();
      setManageFailure(null);
      setNotice({ kind: "changed" });
      return true;
    } catch (err) {
      const failure = readFailure(err);
      setManageFailure(failure);
      setNotice({ kind: "error", failure });
      return false;
    } finally {
      setPendingManage(false);
    }
  }

  async function saveCash(accountKey: string, currency: string, amount: string) {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    const previousAmount = previousCashAmount(dashboard?.accounts ?? [], accountKey, currency);
    const hadBalance = previousAmount !== "0";
    setPendingManage(true);
    try {
      await client.setAccountCash(accountKey, currency, amount);
      await reload();
      setManageFailure(null);
      setNotice({ kind: "saved" });
      if (hadBalance || isZeroAmount(amount)) {
        offerUndo({
          kind: isZeroAmount(amount) ? "deleted" : "saved",
          action: { type: "cash", accountKey, currency, previousAmount },
        });
      }
    } catch (err) {
      const failure = readFailure(err);
      setManageFailure(failure);
      setNotice({ kind: "error", failure });
    } finally {
      setPendingManage(false);
    }
  }

  function markMonthlyUpdate() {
    return saveMonthlyUpdate([]);
  }

  /** Save the entries, then mark the month as done. A failed entry leaves the month open. */
  async function saveMonthlyUpdate(entries: MonthlyEntry[]) {
    const client = clientRef.current;
    if (!client) {
      return false;
    }
    setPendingSnapshot(true);
    try {
      for (const entry of entries) {
        if (entry.kind === "pillar2") {
          await client.upsertPillar2Entry(entry.accountKey, entry.year, entry.valueChf);
        } else {
          await client.setAccountCash(entry.accountKey, entry.currency, entry.amount);
        }
      }
      await client.recordSnapshot({ monthlyCheckin: true });
      await reload();
      setNotice({ kind: "monthly" });
      return true;
    } catch (err) {
      // Entries before the failed one are stored, so show them.
      await reload().catch(() => undefined);
      setNotice({ kind: "error", failure: readFailure(err) });
      return false;
    } finally {
      setPendingSnapshot(false);
    }
  }

  async function importHistoryCsv(csv: string) {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    setPendingHistoryImport(true);
    try {
      const report = await client.importHistory(csv);
      await reload();
      setNotice({
        kind: "historyImported",
        imported: String(report.imported),
        skipped: String(report.skipped),
      });
    } catch (err) {
      setNotice({ kind: "error", failure: readFailure(err) });
    } finally {
      setPendingHistoryImport(false);
    }
  }

  async function refreshDepotHistory() {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    setDepotRefreshing(true);
    try {
      const requestId = depotRequestSeq.current;
      const next = await client.refreshDepotHistory({ ...depotFilters, ownerId: activePersonFilter });
      if (requestId === depotRequestSeq.current) {
        setDepotHistory(next);
      }
    } catch (err) {
      setNotice({ kind: "error", failure: readFailure(err) });
    } finally {
      setDepotRefreshing(false);
    }
  }

  async function refreshMarket() {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    setPendingRefresh(true);
    try {
      const report = await client.refreshPrices();
      await reload();
      setNotice({ kind: "refreshed", banner: classifyRefresh(report), report });
    } catch (err) {
      setNotice({ kind: "error", failure: readFailure(err) });
    } finally {
      setPendingRefresh(false);
    }
  }

  function resolveImportAccount(preferred = importAccount): BrokerAccountKey {
    const brokers = (dashboard?.accounts ?? []).filter((account) => account.kind === "broker");
    if (brokers.some((account) => account.key === preferred)) {
      return preferred;
    }
    return brokers[0]?.key ?? preferred;
  }

  async function previewCsv(file?: File, accountKey = importAccount) {
    const client = clientRef.current;
    if (!client || !file) {
      return;
    }
    const resolvedAccount = resolveImportAccount(accountKey);
    setImportFile(file);
    setPendingPreview(true);
    try {
      const preview = await client.previewCsv(resolvedAccount, t("import.fileFilter"), file);
      setImportPreview(preview);
    } catch (err) {
      setImportPreview(null);
      setNotice({ kind: "error", failure: readFailure(err) });
    } finally {
      setPendingPreview(false);
    }
  }

  async function importCsv(file?: File) {
    const client = clientRef.current;
    const selected = file ?? importFile;
    if (!client) {
      return;
    }
    setPendingImport(true);
    try {
      const report = await client.importCsv(resolveImportAccount(), t("import.fileFilter"), selected);
      if (report) {
        await reload();
        setNotice({ kind: "imported", report });
        setImportPreview(null);
        setImportFile(null);
        setImportOpen(false);
      }
    } catch (err) {
      setNotice({ kind: "error", failure: readFailure(err) });
    } finally {
      setPendingImport(false);
    }
  }

  function cancelImportPreview() {
    setImportPreview(null);
    setImportFile(null);
  }

  function closeImportDrawer() {
    setImportOpen(false);
    cancelImportPreview();
  }

  async function openDetail(query: PositionQuery, fromAccount = false) {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    try {
      setDetailFromAccount(fromAccount);
      setDetailQuery(query);
      setDetail(await client.getPositionDetail(query));
      setAliases(await client.listIsinAliases());
    } catch (err) {
      setNotice({ kind: "error", failure: readFailure(err) });
    }
  }

  async function mutate(action: LedgerChange, refresh: Reload = reload) {
    const client = clientRef.current;
    if (!client) {
      return false;
    }
    try {
      await action(client);
      await refresh();
      setManageFailure(null);
      // A change that went through retires the error left by an earlier attempt.
      setNotice((current) => (current?.kind === "error" ? null : current));
      return true;
    } catch (err) {
      const failure = readFailure(err);
      setManageFailure(failure);
      setNotice({ kind: "error", failure });
      return false;
    }
  }

  /** The manage drawer holds the account hub. It opens without an error left over from earlier. */
  function openManage() {
    setManageFailure(null);
    setManageHubOpen(true);
    const client = clientRef.current;
    if (client) {
      void client.listIsinAliases().then(setAliases).catch(() => undefined);
    }
  }

  function openManageEditor() {
    setManageFailure(null);
    setManageOpen(true);
  }

  /** Leave an open account or position detail for the account hub, so the hub is not hidden behind it. */
  function manageFromDetail() {
    setAccountRow(null);
    setDetail(null);
    setDetailQuery(null);
    setDetailFromAccount(false);
    openManage();
  }

  /** Switch the main tab and close leftover position or account overlays. */
  function navigateToView(next: DashboardView) {
    setView(next);
    setWealthPane("home");
    setManageHubOpen(false);
    setExpandedPositionId(null);
    setPositionsAccountKey(null);
    setDetail(null);
    setDetailQuery(null);
    setDetailFromAccount(false);
    setAccountRow(null);
  }

  function authErrorMessage(err: unknown, fallback: MessageKey): string {
    const failure = readFailure(err);
    if (failure.code === "too_many_attempts") {
      return t("auth.rateLimited");
    }
    if (isErrorCode(failure.code)) {
      return t(`errors.${failure.code}`);
    }
    return t(fallback);
  }

  async function completeSetup(
    password: string,
    passwordConfirm: string,
    setupCode: string,
    setupMode: VaultKeyMode = "local_password",
  ) {
    setLoginPending(true);
    setSetupError(null);
    if (password !== passwordConfirm) {
      setSetupError(t("auth.passwordMismatch"));
      setLoginPending(false);
      return;
    }
    if (password.length < 10) {
      setSetupError(t("auth.passwordTooShort"));
      setLoginPending(false);
      return;
    }
    try {
      const result = await setupVault(password, passwordConfirm, setupCode, setupMode);
      if (result.recoveryKey) {
        window.sessionStorage.setItem("kinworth.recoveryKey", result.recoveryKey);
        setRecoveryKey(result.recoveryKey);
      }
      setVaultKeyMode(setupMode);
      setVaultState("unlocked");
      setAuthenticated(true);
      const health = await probeHealth();
      if (health) {
        setSessionUser(health.user);
        setAuthenticated(health.authenticated);
        setVaultKeyMode(health.vaultKeyMode);
        setOpenbaoAvailable(health.openbaoAvailable);
      }
      setReloadToken((value) => value + 1);
    } catch (err) {
      setSetupError(authErrorMessage(err, "auth.passwordTooShort"));
    } finally {
      setLoginPending(false);
    }
  }

  async function unlock(password: string, username?: string) {
    setLoginPending(true);
    setLoginError(null);
    try {
      const health = await login(password, username);
      clientRef.current = null;
      setAuthenticated(health.authenticated);
      setVaultState(health.state);
      setVaultKeyMode(health.vaultKeyMode);
      setOpenbaoAvailable(health.openbaoAvailable);
      setSessionUser(health.user);
      setReloadToken((value) => value + 1);
    } catch (err) {
      setLoginError(authErrorMessage(err, "auth.invalid"));
    } finally {
      setLoginPending(false);
    }
  }

  async function recover(recovery: string, newPassword: string) {
    setLoginPending(true);
    setRecoverError(null);
    if (newPassword.length < 10) {
      setRecoverError(t("auth.passwordTooShort"));
      setLoginPending(false);
      return;
    }
    try {
      const result = await recoverVault(recovery, newPassword);
      window.sessionStorage.setItem("kinworth.recoveryKey", result.recoveryKey);
      setRecoveryKey(result.recoveryKey);
      setRecoverOpen(false);
      setVaultState("unlocked");
      setAuthenticated(true);
    } catch (err) {
      setRecoverError(authErrorMessage(err, "auth.recoverInvalid"));
    } finally {
      setLoginPending(false);
    }
  }

  async function signOut() {
    await logout();
    setAuthenticated(false);
    setSessionUser(null);
    setDashboard(null);
    clientRef.current = null;
  }

  async function lockNow() {
    await lockVault();
    setAuthenticated(false);
    setVaultState("locked");
    setSessionUser(null);
    setDashboard(null);
    clientRef.current = null;
  }

  async function retryKmsUnlock() {
    setLoginPending(true);
    setLoginError(null);
    try {
      const health = await retryOpenBaoUnlock();
      setVaultState(health.state);
      setVaultKeyMode(health.vaultKeyMode);
      setAuthenticated(health.authenticated);
      setSessionUser(health.user);
    } catch (err) {
      setLoginError(authErrorMessage(err, "auth.kmsLockedDescription"));
    } finally {
      setLoginPending(false);
    }
  }

  async function submitPasswordChange(currentPassword: string, newPassword: string) {
    setChangePasswordPending(true);
    setChangePasswordError(null);
    if (newPassword.length < 10) {
      setChangePasswordError(t("auth.passwordTooShort"));
      setChangePasswordPending(false);
      return;
    }
    try {
      await changePassword(currentPassword, newPassword);
      setChangePasswordOpen(false);
    } catch (err) {
      setChangePasswordError(authErrorMessage(err, "auth.invalid"));
    } finally {
      setChangePasswordPending(false);
    }
  }

  if (mode === "web" && recoveryKey) {
    return (
      <RecoveryKeyCard
        recoveryKey={recoveryKey}
        onContinue={() => {
          window.sessionStorage.removeItem("kinworth.recoveryKey");
          setRecoveryKey(null);
          clientRef.current = null;
          setReloadToken((value) => value + 1);
        }}
      />
    );
  }

  if (mode === "web" && vaultState === "needs_setup") {
    return (
      <SetupCard
        pending={loginPending}
        error={setupError}
        hasExistingData={hasExistingData}
        openbaoAvailable={openbaoAvailable}
        onSubmit={(password, passwordConfirm, setupCode, setupMode) =>
          void completeSetup(password, passwordConfirm, setupCode, setupMode)
        }
      />
    );
  }

  if (mode === "web" && recoverOpen) {
    return (
      <RecoverCard
        pending={loginPending}
        error={recoverError}
        onSubmit={(key, newPassword) => void recover(key, newPassword)}
        onBack={() => {
          setRecoverOpen(false);
          setRecoverError(null);
        }}
      />
    );
  }

  if (mode === "web" && (vaultState === "locked" || (authRequired && !authenticated))) {
    return (
      <LoginCard
        pending={loginPending}
        error={loginError}
        oidcEnabled={oidcEnabled}
        oidcProviderName={oidcProviderName}
        vaultUnlocked={vaultState === "unlocked"}
        kmsMode={vaultKeyMode === "openbao_kms"}
        onSubmit={(password, username) => void unlock(password, username)}
        onForgot={() => setRecoverOpen(true)}
        onRetryOpenBao={() => void retryKmsUnlock()}
      />
    );
  }

  const showingHoldings = view === "wealth";
  const quoteWarningCount =
    ready && visibleDashboard && showingHoldings ? visibleDashboard.unpricedOpenCount : 0;
  const depotQuery = { ...depotFilters, ownerId: activePersonFilter };

  /** Run a change and keep the buttons of the management screens disabled meanwhile. */
  function manage(change: LedgerChange) {
    setPendingManage(true);
    return mutate(change).finally(() => setPendingManage(false));
  }

  function changeCashflow(change: LedgerChange) {
    setPendingCashflow(true);
    return mutate(change, reloadCashflow).finally(() => setPendingCashflow(false));
  }

  function deleteExpense(expense: RecurringExpenseView) {
    void mutate((client) => client.deleteExpense(expense.id), reloadCashflow).then((ok) => {
      if (ok) {
        offerUndo({
          kind: "deleted",
          action: { type: "expenseDelete", previous: expenseToInput(expense) },
        });
      }
    });
  }

  function deleteAllocation(kind: AllocationKind, id: number) {
    const rows = kind === "saving" ? cashflow?.savings : cashflow?.taxes;
    const previous = rows?.find((row) => row.id === id);
    void mutate(
      (client) => (kind === "saving" ? client.deleteSaving(id) : client.deleteTax(id)),
      reloadCashflow,
    ).then((ok) => {
      if (ok && previous) {
        offerUndo({
          kind: "deleted",
          action: { type: "allocationDelete", kind, previous: allocationToInput(previous) },
        });
      }
    });
  }

  function saveAllocation(kind: AllocationKind, previous: RecurringSavingView | undefined, input: RecurringSavingInput) {
    void changeCashflow(async (client) => {
      if (kind === "saving") {
        await (previous ? client.updateSaving(previous.id, input) : client.createSaving(input));
      } else {
        await (previous ? client.updateTax(previous.id, input) : client.createTax(input));
      }
      setEntry(null);
    }).then((ok) => {
      if (ok && previous) {
        offerUndo({
          kind: "saved",
          action: { type: "allocationUpdate", kind, id: previous.id, previous: allocationToInput(previous) },
        });
      }
    });
  }

  const manualHandlers = {
    onCreateManual: (input: ManualItemInput) => {
      void manage((client) => client.createManualItem(input));
    },
    onUpdateManual: (id: number, input: ManualItemInput) => {
      const previous = dashboard?.manuals.find((row) => row.id === id);
      void manage((client) => client.updateManualItem(id, input)).then((ok) => {
        if (ok && previous) {
          offerUndo({
            kind: "saved",
            action: { type: "manualUpdate", id, previous: manualToInput(previous) },
          });
        }
      });
    },
    onDeleteManual: (id: number) => {
      const previous = dashboard?.manuals.find((row) => row.id === id);
      void mutate((client) => client.deleteManualItem(id)).then((ok) => {
        if (ok && previous) {
          offerUndo({
            kind: "deleted",
            action: { type: "manualDelete", previous: manualToInput(previous) },
          });
        }
      });
    },
  };

  /** Detail of the open position. The positions list and the account drawer both show it. */
  function renderPositionDetail(afterDelete: () => void, onBack?: () => void) {
    if (!detail || !dashboard) {
      return null;
    }
    return (
      <PositionDetail
        key={`${detail.kind}-${detail.accountKey}-${detail.instrument}-${detail.price ?? ""}-${detail.ticker ?? ""}`}
        detail={detail}
        baseCurrency={dashboard.headline.baseCurrency}
        accounts={dashboard.accounts}
        members={dashboard.familyMembers}
        pendingTicker={pendingTicker}
        pendingPrice={pendingPrice}
        pendingAlias={pendingAlias}
        aliases={aliases}
        portfolioIsins={dashboard.holdings.map((row) => row.isin)}
        onBack={onBack}
        onSaveTicker={(symbol, exchange, currency) => {
          setPendingTicker(true);
          void mutate(async (client) => {
            await client.setInstrumentTicker({
              isin: detail.instrument,
              symbol,
              exchange,
              currency,
            });
            if (detailQuery) {
              setDetail(await client.getPositionDetail(detailQuery));
            }
            setNotice({ kind: "ticker" });
          }).finally(() => setPendingTicker(false));
        }}
        onSavePrice={(price, currency, date) => {
          setPendingPrice(true);
          void mutate(async (client) => {
            await client.setManualPrice(
              detail.kind === "crypto"
                ? { symbol: detail.instrument, price, currency, date }
                : { isin: detail.instrument, price, currency, date },
            );
            if (detailQuery) {
              setDetail(await client.getPositionDetail(detailQuery));
            }
            setNotice({ kind: "price" });
          }).finally(() => setPendingPrice(false));
        }}
        onClearPrice={() => {
          setPendingPrice(true);
          void mutate(async (client) => {
            await client.clearManualPrice(
              detail.kind === "crypto" ? { symbol: detail.instrument } : { isin: detail.instrument },
            );
            if (detailQuery) {
              setDetail(await client.getPositionDetail(detailQuery));
            }
            setNotice({ kind: "priceCleared" });
          }).finally(() => setPendingPrice(false));
        }}
        onSaveAlias={(toIsin, note) => {
          setPendingAlias(true);
          void mutate(async (client) => {
            await client.upsertIsinAlias({
              fromIsin: detail.instrument,
              toIsin,
              note: note || null,
            });
            setAliases(await client.listIsinAliases());
            if (detailQuery) {
              const nextQuery = { ...detailQuery, instrument: toIsin };
              setDetailQuery(nextQuery);
              setDetail(await client.getPositionDetail(nextQuery));
            }
            setNotice({ kind: "alias" });
          }).finally(() => setPendingAlias(false));
        }}
        onDeleteAlias={(fromIsin) => {
          setPendingAlias(true);
          void mutate(async (client) => {
            await client.deleteIsinAlias(fromIsin);
            setAliases(await client.listIsinAliases());
            if (detailQuery) {
              setDetail(await client.getPositionDetail(detailQuery));
            }
            setNotice({ kind: "alias" });
          }).finally(() => setPendingAlias(false));
        }}
        onEdit={manageFromDetail}
        onDelete={() => {
          if (detail.kind === "crypto") {
            const holding = cryptoRowForQuery(dashboard.crypto, detailQuery);
            if (holding) {
              void mutate((client) => client.deleteCrypto(holding.id)).then((ok) => {
                if (ok) {
                  offerUndo({
                    kind: "deleted",
                    action: {
                      type: "cryptoDelete",
                      previous: cryptoToInput(holding),
                    },
                  });
                }
              });
            }
          }
          if (detail.kind === "manual") {
            const item = dashboard.manuals.find((row) => row.id === Number(detail.instrument));
            void mutate((client) => client.deleteManualItem(Number(detail.instrument))).then((ok) => {
              if (ok && item) {
                offerUndo({
                  kind: "deleted",
                  action: { type: "manualDelete", previous: manualToInput(item) },
                });
              }
            });
          }
          setDetail(null);
          afterDelete();
        }}
      />
    );
  }

  return (
    <div className="mx-auto flex min-h-dvh min-w-0 max-w-[1280px] flex-col gap-4 overflow-x-hidden py-4 pb-[calc(5.75rem+env(safe-area-inset-bottom))] pl-[max(0.75rem,env(safe-area-inset-left))] pr-[max(0.75rem,env(safe-area-inset-right))] md:px-5 md:pb-4">
      <Header
        view={view}
        members={dashboard?.familyMembers ?? []}
        personFilter={activePersonFilter}
        pendingRefresh={pendingRefresh}
        lastMarketRefreshAt={dashboard?.lastMarketRefreshAt ?? null}
        cachedQuoteCount={dashboard?.cachedQuoteCount ?? 0}
        fallbackQuoteCount={dashboard?.fallbackQuoteCount ?? 0}
        onView={navigateToView}
        onPersonFilter={changePersonFilter}
        onRefresh={() => {
          void refreshMarket();
        }}
        onManage={openManage}
        onSettings={sessionUser?.role === "admin" ? () => navigateToView("settings") : undefined}
        onLogout={mode === "web" && authRequired ? () => void signOut() : undefined}
        onLockVault={
          mode === "web" && authRequired && vaultKeyMode === "local_password" ? () => void lockNow() : undefined
        }
        user={sessionUser}
      />
      {changePasswordOpen ? (
        <ChangePasswordCard
          pending={changePasswordPending}
          error={changePasswordError}
          onSubmit={(currentPassword, newPassword) => void submitPasswordChange(currentPassword, newPassword)}
          onCancel={() => {
            setChangePasswordOpen(false);
            setChangePasswordError(null);
          }}
        />
      ) : null}
      {preview ? (
        <p className="rounded-xl bg-sand px-3 py-2 text-sm text-gold" role="status">
          {t("preview.banner")}
        </p>
      ) : null}
      <QuoteStatusBanners
        refresh={notice?.kind === "refreshed" ? { banner: notice.banner, report: notice.report } : null}
        unpricedCount={quoteWarningCount}
        onDismissRefresh={() => setNotice(null)}
      />
      <NoticeBanner
        notice={notice?.kind === "refreshed" ? null : notice}
        onRetry={() => setReloadToken((value) => value + 1)}
      />
      {ready && dashboard && visibleDashboard && manageHubOpen ? (
        <ManageHub
          members={dashboard.familyMembers}
          accounts={dashboard.accounts}
          manuals={dashboard.manuals}
          aliases={aliases}
          unpricedCount={dashboard.unpricedOpenCount}
          lastMarketRefreshAt={dashboard.lastMarketRefreshAt ?? null}
          lastImportAt={historyStatus?.lastImportAt ?? null}
          preview={preview}
          onClose={() => setManageHubOpen(false)}
          onOpenAccounts={openManageEditor}
          onImport={() => setImportOpen(true)}
          onOpenManuals={() => {
            setManageHubOpen(false);
            navigateToView("wealth");
            setWealthPane("manuals");
          }}
          onOpenQuotes={openManageEditor}
          onOpenMembers={openManageEditor}
          onRefresh={() => {
            void refreshMarket();
          }}
          onLockVault={
            mode === "web" && authRequired && vaultKeyMode === "local_password" ? () => void lockNow() : undefined
          }
          onChangePassword={
            mode === "web" && authRequired && vaultKeyMode === "local_password"
              ? () => setChangePasswordOpen(true)
              : undefined
          }
        />
      ) : view === "settings" && sessionUser?.role === "admin" ? (
        <SettingsPage
          vaultUnlocked={vaultState === "unlocked"}
          onChangePassword={
            vaultKeyMode === "local_password" ? () => setChangePasswordOpen(true) : undefined
          }
        />
      ) : ready && dashboard && visibleDashboard ? (
        view === "mortgage" ? (
          <div className="view-swap flex min-w-0 flex-col gap-4">
            <MortgageBoard
              key={activePersonFilter ?? "all"}
              dashboard={dashboard}
              cashflow={cashflow}
              personFilter={activePersonFilter}
              assumptionsOpen={assumptionsOpen}
              onAssumptionsOpen={setAssumptionsOpen}
            />
          </div>
        ) : view === "planning" ? (
          <div className="view-swap flex min-w-0 flex-col gap-4">
            <ProjectionBoard
              key={activePersonFilter ?? "all"}
              dashboard={dashboard}
              cashflow={cashflow}
              personFilter={activePersonFilter}
              assumptionsOpen={assumptionsOpen}
              onAssumptionsOpen={setAssumptionsOpen}
              loadHorizon={() => {
                const client = clientRef.current;
                return client
                  ? client.loadProjectionHorizon()
                  : Promise.resolve({ horizonYears: 5, persisted: false });
              }}
              saveHorizon={async (horizonYears) => {
                const client = clientRef.current;
                if (client) {
                  await client.saveProjectionHorizon(horizonYears);
                }
              }}
            />
          </div>
        ) : view === "cashflow" && cashflow ? (
          <div className="view-swap flex min-w-0 flex-col gap-4">
            <CashflowBoard
              cashflow={cashflow}
              personFilter={activePersonFilter}
              onEditIncome={(memberId) => setEntry({ kind: "income", memberId })}
              onEditExpense={(expense) => setEntry({ kind: "expense", expense })}
              onEditSaving={({ id }) => {
                // The person filter shows one share. The editor needs all of them.
                const saving = cashflow.savings?.find((row) => row.id === id);
                setEntry({ kind: "saving", saving });
              }}
              onEditTax={({ id }) => {
                const tax = cashflow.taxes?.find((row) => row.id === id);
                setEntry({ kind: "tax", tax });
              }}
              onDeleteExpense={(id) => {
                const previous = cashflow.expenses.find((expense) => expense.id === id);
                if (previous) {
                  deleteExpense(previous);
                }
              }}
              onDeleteSaving={(id) => deleteAllocation("saving", id)}
              onDeleteTax={(id) => deleteAllocation("tax", id)}
              onAddIncome={() => setEntry({ kind: "income" })}
              onAddExpense={() => setEntry({ kind: "expense" })}
              onAddTax={() => setEntry({ kind: "tax" })}
              onAddSaving={() => setEntry({ kind: "saving" })}
              onManageCategories={(kind) => {
                setCategoryKind(kind);
                setCategoriesOpen(true);
              }}
            />
          </div>
        ) : (
          <div className="view-swap flex min-w-0 flex-col gap-4">
            {ledgerAccountCount(visibleDashboard) === 0 ? (
              <EmptyState kind="ledger" onCreate={openManage} />
            ) : null}
            {wealthPane === "positions" ? (
              <PositionsView
                dashboard={visibleDashboard}
                detail={detail}
                expandedId={expandedPositionId}
                accountKey={positionsAccountKey}
                onBack={() => {
                  setWealthPane("home");
                  setPositionsAccountKey(null);
                  setExpandedPositionId(null);
                  setDetail(null);
                  setDetailQuery(null);
                }}
                onExpand={(row) => {
                  if (!row) {
                    setExpandedPositionId(null);
                    setDetail(null);
                    setDetailQuery(null);
                    return;
                  }
                  setExpandedPositionId(row.id);
                  void openDetail(positionQuery(row));
                }}
                detailPanel={
                  detailFromAccount ? null : renderPositionDetail(() => setExpandedPositionId(null))
                }
              />
            ) : wealthPane === "manuals" ? (
              <div className="flex min-w-0 flex-col gap-4">
                <button
                  type="button"
                  onClick={() => setWealthPane("home")}
                  className="w-fit text-sm font-semibold text-muted hover:text-ink"
                >
                  ← {t("wealthHome.back")}
                </button>
                <h1 className="font-serif text-3xl tracking-tight">{t("manageHub.manualsTitle")}</h1>
                <p className="text-sm text-muted">{t("manageHub.manualsPageHint")}</p>
                <ManualItemsPanel
                  members={dashboard.familyMembers}
                  manuals={dashboard.manuals}
                  pending={pendingManage}
                  {...manualHandlers}
                />
              </div>
            ) : wealthPane === "history" ? (
              <div className="flex min-w-0 flex-col gap-4">
                <button
                  type="button"
                  onClick={() => setWealthPane("home")}
                  className="w-fit text-sm font-semibold text-muted hover:text-ink"
                >
                  ← {t("wealthHome.back")}
                </button>
                <h1 className="font-serif text-3xl tracking-tight">{t("wealthHome.historyPage")}</h1>
                <HistoryView
                  points={history}
                  wealth={wealth}
                  totals={totals}
                  status={historyStatus}
                  baseCurrency={dashboard.headline.baseCurrency}
                  pendingMark={pendingSnapshot}
                  pendingImport={pendingHistoryImport}
                  embedded
                  initialSeries={defaultHistorySeries(
                    wealth.points.length,
                    dashboardHasDepotTransactions(visibleDashboard.accounts),
                  )}
                  depot={depotHistory}
                  depotFilters={depotQuery}
                  depotLoading={depotLoading}
                  depotRefreshing={depotRefreshing}
                  onDepotFilters={(filters) =>
                    setDepotFilters((current) =>
                      current.range === filters.range &&
                      current.category === filters.category &&
                      current.accountKey === filters.accountKey
                        ? current
                        : {
                            range: filters.range ?? current.range,
                            category: filters.category ?? current.category,
                            accountKey: filters.accountKey ?? null,
                          },
                    )
                  }
                  onRefreshDepot={() => {
                    void refreshDepotHistory();
                  }}
                  onImport={(csv) => {
                    void importHistoryCsv(csv);
                  }}
                  onMarkMonthly={() => {
                    void markMonthlyUpdate();
                  }}
                />
                <MonthlyUpdateCard
                  accounts={visibleDashboard.accounts}
                  members={dashboard.familyMembers}
                  monthLabel={monthName(t, new Date().getMonth() + 1)}
                  yearLabel={String(new Date().getFullYear())}
                  pending={pendingSnapshot || pendingManage}
                  monthlyOpen={monthlyUpdateOpen(history)}
                  onSave={saveMonthlyUpdate}
                />
              </div>
            ) : wealthPane !== "home" && totals ? (
              <PillarDrilldown
                dashboard={visibleDashboard}
                bucket={wealthPane}
                members={dashboard.familyMembers}
                onBack={() => setWealthPane("home")}
                onOpenAccount={setAccountRow}
                onOpenPositions={(accountKey) => {
                  setPositionsAccountKey(accountKey ?? null);
                  setWealthPane("positions");
                }}
                onImport={(accountKey) => {
                  setImportAccount(accountKey);
                  setImportOpen(true);
                }}
              />
            ) : totals ? (
              <WealthHome
                dashboard={visibleDashboard}
                totals={totals}
                wealth={wealth}
                monthlyOpen={monthlyUpdateOpen(history)}
                monthLabel={monthName(t, new Date().getMonth() + 1)}
                onOpenBucket={(id) => setWealthPane(id)}
                onOpenPositions={() => {
                  setPositionsAccountKey(null);
                  setWealthPane("positions");
                }}
                onOpenHistory={() => setWealthPane("history")}
                onImport={() => setImportOpen(true)}
                onManual={() => setWealthPane("manuals")}
                onMonthly={() => setWealthPane("history")}
              />
            ) : null}
            {!visibleDashboard.hasTransactions ? <EmptyState /> : null}
          </div>
        )
      ) : (
        <p className="text-sm text-muted">{t("common.loading")}</p>
      )}
      <Drawer title={t("manage.title")} open={manageOpen} onClose={() => setManageOpen(false)}>
        {dashboard ? (
          <ManageDrawer
            members={dashboard.familyMembers}
            accounts={dashboard.accounts}
            institutions={dashboard.institutions ?? []}
            crypto={dashboard.crypto}
            manuals={dashboard.manuals}
            pending={pendingManage}
            failure={manageFailure}
            onCreateInstitution={(name) => {
              void manage((client) => client.createInstitution(name));
            }}
            onRenameInstitution={(id, name) => {
              void manage((client) => client.renameInstitution(id, name));
            }}
            onPreviewInstitutionDelete={(id) => {
              const client = clientRef.current;
              if (!client) {
                return Promise.reject({ code: "unavailable", detail: "" });
              }
              return client.previewInstitutionDelete(id);
            }}
            onDeleteInstitution={(id) => {
              void manage((client) => client.deleteInstitution(id));
            }}
            onSaveCash={(accountKey, currency, amount) => {
              void saveCash(accountKey, currency, amount);
            }}
            onSavePillar2Entry={(accountKey, year, valueChf) => {
              void savePillar2Entry(accountKey, year, valueChf);
            }}
            onDeletePillar2Entry={(accountKey, year) => {
              void deletePillar2Entry(accountKey, year);
            }}
            onSaveCashEntry={(accountKey, entry) => {
              void changeLedger((client) => client.saveCashEntry(accountKey, entry));
            }}
            onDeleteCashEntry={(accountKey, entry) => {
              void deleteCashEntry(accountKey, entry);
            }}
            onPreviewAccountDelete={(accountKey) => {
              const client = clientRef.current;
              if (!client) {
                return Promise.reject({ code: "unavailable", detail: "" });
              }
              return client.previewAccountDelete(accountKey);
            }}
            onDeleteAccount={(accountKey) => {
              void manage((client) => client.deleteAccount(accountKey));
            }}
            onImportAccount={(accountKey) => {
              setImportAccount(accountKey);
              setManageOpen(false);
              setImportOpen(true);
            }}
            onOpenAccountPositions={(accountKey) => {
              const row = pillars
                .flatMap((group) => [...group.cash, ...group.investments])
                .find((item) => item.accountKey === accountKey && item.bucket === "investments");
              if (row) {
                setManageOpen(false);
                setAccountRow(row);
              }
            }}
            onAddMember={(name) => {
              void manage((client) => client.createFamilyMember(name));
            }}
            onRenameMember={(id, name) => {
              void manage((client) => client.renameFamilyMember(id, name));
            }}
            onDeleteMember={(id) => {
              void mutate((client) => client.deleteFamilyMember(id));
            }}
            onCreateAccount={(input: AccountInput) => {
              return manage((client) => client.createAccount(input));
            }}
            onUpdateAccount={(accountKey, input: AccountUpdate) => {
              void manage((client) => client.updateAccount(accountKey, input));
            }}
            onCreateCoin={(input: CryptoInput) => {
              return manage((client) => client.createCrypto(input));
            }}
            onUpdateCoin={(id, input) => {
              const previous = dashboard.crypto.find((row) => row.id === id);
              void manage((client) => client.updateCrypto(id, input)).then((ok) => {
                if (ok && previous) {
                  offerUndo({
                    kind: "saved",
                    action: { type: "cryptoUpdate", id, previous: cryptoToInput(previous) },
                  });
                  }
                });
            }}
            onDeleteCoin={(id) => {
              const previous = dashboard.crypto.find((row) => row.id === id);
              void mutate((client) => client.deleteCrypto(id)).then((ok) => {
                if (ok && previous) {
                  offerUndo({
                    kind: "deleted",
                    action: {
                      type: "cryptoDelete",
                      previous: cryptoToInput(previous),
                    },
                  });
                }
              });
            }}
            onSaveCoinPrice={(symbol, price, currency, date) => {
              void mutate((client) => client.setCryptoPrice(symbol, price, currency, date));
            }}
            onClearCoinPrice={(symbol) => {
              void mutate((client) => client.clearManualPrice({ symbol }));
            }}
            {...manualHandlers}
          />
        ) : null}
      </Drawer>
      <Drawer
        title={
          entry?.kind === "income"
            ? entry?.memberId
              ? t("cashflowEntry.editIncomeTitle")
              : t("cashflowEntry.addIncomeTitle")
            : entry?.kind === "saving"
              ? entry?.saving
                ? t("cashflowEntry.editSavingTitle")
                : t("cashflowEntry.addSavingTitle")
              : entry?.kind === "tax"
                ? entry?.tax
                  ? t("cashflowEntry.editTaxTitle")
                  : t("cashflowEntry.addTaxTitle")
                : entry?.expense
                  ? t("cashflowEntry.editExpenseTitle")
                  : t("cashflowEntry.addExpenseTitle")
        }
        open={entry !== null}
        onClose={() => setEntry(null)}
      >
        {cashflow && entry ? (
          <CashflowEntryEditor
            key={`${entry.kind}-${entry.expense?.id ?? entry.saving?.id ?? entry.tax?.id ?? entry.memberId ?? "new"}`}
            members={cashflow.members}
            kind={entry.kind}
            expense={entry.expense ?? null}
            saving={entry.saving}
            tax={entry.tax}
            incomes={cashflow.incomes}
            expenseCategories={cashflow.expenseCategories ?? DEFAULT_EXPENSE_CATEGORIES}
            savingCategories={cashflow.savingCategories ?? DEFAULT_SAVING_CATEGORIES}
            taxCategories={cashflow.taxCategories ?? DEFAULT_TAX_CATEGORIES}
            pending={pendingCashflow}
            initialIncomeMemberId={entry.memberId}
            onKindChange={(kind) => setEntry({ ...entry, kind })}
            onCancel={() => setEntry(null)}
            onSaveExpense={(input: RecurringExpenseInput) => {
              const previous = entry.expense;
              void changeCashflow(async (client) => {
                await (previous ? client.updateExpense(previous.id, input) : client.createExpense(input));
                setEntry(null);
              }).then((ok) => {
                if (ok && previous) {
                  offerUndo({
                    kind: "saved",
                    action: { type: "expenseUpdate", id: previous.id, previous: expenseToInput(previous) },
                  });
                }
              });
            }}
            onSaveSaving={(input) => saveAllocation("saving", entry.saving, input)}
            onSaveTax={(input) => saveAllocation("tax", entry.tax, input)}
            onSaveIncome={(memberId, input) => {
              const previousRows = incomeUndoRows([{ memberId, input }], cashflow.incomes);
              void changeCashflow(async (client) => {
                await client.upsertMemberIncome(memberId, input);
                setEntry(null);
              }).then((ok) => {
                if (ok && previousRows.length > 0) {
                  offerUndo({ kind: "saved", action: { type: "income", rows: previousRows } });
                }
              });
            }}
            onCreateCategory={async (kind, name, color) => {
              const client = clientRef.current;
              if (!client) {
                return null;
              }
              try {
                const created = await client.createCashflowCategory({ kind, name, color });
                await reloadCashflow();
                return created;
              } catch (err) {
                const failure = readFailure(err);
                setNotice({ kind: "error", failure });
                return null;
              }
            }}
            onDeleteExpense={
              entry.expense
                ? () => {
                    deleteExpense(entry.expense!);
                    setEntry(null);
                  }
                : undefined
            }
            onDeleteSaving={
              entry.saving
                ? () => {
                    deleteAllocation("saving", entry.saving!.id);
                    setEntry(null);
                  }
                : undefined
            }
            onDeleteTax={
              entry.tax
                ? () => {
                    deleteAllocation("tax", entry.tax!.id);
                    setEntry(null);
                  }
                : undefined
            }
          />
        ) : null}
      </Drawer>
      <Drawer title={t("cashflowCategories.title")} open={categoriesOpen} onClose={() => setCategoriesOpen(false)}>
        {cashflow ? (
          <CashflowCategoryManager
            key={categoryKind}
            expenseCategories={cashflow.expenseCategories ?? DEFAULT_EXPENSE_CATEGORIES}
            savingCategories={cashflow.savingCategories ?? DEFAULT_SAVING_CATEGORIES}
            taxCategories={cashflow.taxCategories ?? DEFAULT_TAX_CATEGORIES}
            pending={pendingCashflow}
            initialKind={categoryKind}
            onCreate={(kind, name, color) => {
              void changeCashflow((client) => client.createCashflowCategory({ kind, name, color }));
            }}
            onUpdate={(slug, name, color) => {
              void changeCashflow((client) => client.updateCashflowCategory(slug, { name, color }));
            }}
            onDelete={(slug, reassignTo) => {
              void changeCashflow((client) => client.deleteCashflowCategory(slug, reassignTo));
            }}
          />
        ) : null}
      </Drawer>
      <Drawer title={t("import.title")} open={importOpen} onClose={closeImportDrawer}>
        <ImportPanel
          accountKey={importAccount}
          accounts={dashboard?.accounts ?? []}
          members={dashboard?.familyMembers ?? []}
          pending={pendingImport}
          previewing={pendingPreview}
          preview={importPreview}
          fileName={importFile?.name ?? null}
          onAccount={(accountKey) => {
            setImportAccount(accountKey);
            if (importFile) {
              void previewCsv(importFile, accountKey);
            }
          }}
          onCreateAccount={(input) => {
            void mutate(async (client) => {
              const created = await client.createAccount(input);
              setImportAccount(created.key);
            });
          }}
          onFile={(file) => {
            void previewCsv(file);
          }}
          onConfirm={() => {
            void importCsv();
          }}
          onCancelPreview={cancelImportPreview}
        />
      </Drawer>
      {accountRow && visibleDashboard ? (
        <AccountDrawer
          dashboard={visibleDashboard}
          row={accountRow}
          members={dashboard?.familyMembers ?? []}
          totalWealth={totals?.totalWealth ?? null}
          depot={drawerDepot}
          depotFilters={{ range: drawerDepotRange, category: "all", accountKey: accountRow.accountKey, ownerId: accountRow.ownerId }}
          depotLoading={drawerDepotLoading}
          depotRefreshing={drawerDepotRefreshing}
          pendingPillar2={pendingManage}
          onDepotFilters={(filters) => {
            if (filters.range) {
              setDrawerDepotRange(filters.range);
            }
          }}
          onRefreshDepot={() => {
            const client = clientRef.current;
            if (!client || !accountRow) {
              return;
            }
            const requestId = drawerDepotSeq.current + 1;
            drawerDepotSeq.current = requestId;
            setDrawerDepotRefreshing(true);
            void client
              .refreshDepotHistory({
                range: drawerDepotRange,
                category: "all",
                accountKey: accountRow.accountKey,
                ownerId: accountRow.ownerId,
              })
              .then((next) => {
                if (requestId === drawerDepotSeq.current) {
                  setDrawerDepot(next);
                }
              })
              .catch((err: unknown) => {
                setNotice({ kind: "error", failure: readFailure(err) });
              })
              .finally(() => {
                if (requestId === drawerDepotSeq.current) {
                  setDrawerDepotRefreshing(false);
                }
              });
          }}
          onSavePillar2Entry={(accountKey, year, valueChf) => {
            void savePillar2Entry(accountKey, year, valueChf);
          }}
          onDeletePillar2Entry={(accountKey, year) => {
            void deletePillar2Entry(accountKey, year);
          }}
          onClose={() => {
            setAccountRow(null);
            setDetail(null);
            setDetailQuery(null);
            setDetailFromAccount(false);
          }}
          onBack={() => {
            setDetail(null);
            setDetailQuery(null);
            setDetailFromAccount(false);
          }}
          onOpenPosition={(position) => {
            void openDetail(positionQuery(position), true);
          }}
          onManage={manageFromDetail}
        >
          {detailFromAccount
            ? renderPositionDetail(() => setDetailFromAccount(false), () => {
                setDetail(null);
                setDetailQuery(null);
                setDetailFromAccount(false);
              })
            : null}
        </AccountDrawer>
      ) : null}
      <BottomNav view={view} onView={navigateToView} isAdmin={sessionUser?.role === "admin"} />
      {undoOffer ? (
        <UndoToast
          toastId={undoOffer.id}
          kind={undoOffer.kind}
          pending={undoPending}
          error={undoError}
          onUndo={() => {
            void undoLastChange();
          }}
          onDismiss={() => {
            setUndoOffer(null);
            setUndoError(false);
          }}
        />
      ) : null}
    </div>
  );
}

/** Confirmation shown after an action that needs no further detail. */
const SAVED_NOTICE_KEYS = {
  saved: "cash.saved",
  changed: "undo.saved",
  snapshot: "history.recorded",
  monthly: "timeline.marked",
  ticker: "detailTicker.saved",
  price: "detailPrice.saved",
  priceCleared: "detailPrice.cleared",
  alias: "detailAlias.saved",
  undone: "undo.restored",
} as const satisfies Partial<Record<Notice["kind"], MessageKey>>;

type SavedNotice = Extract<Notice, { kind: keyof typeof SAVED_NOTICE_KEYS }>;

function isSavedNotice(notice: Notice): notice is SavedNotice {
  return notice.kind in SAVED_NOTICE_KEYS;
}

function NoticeBanner({
  notice,
  onRetry,
}: {
  notice: Exclude<Notice, { kind: "refreshed" }> | null;
  onRetry: () => void;
}) {
  const { t } = useI18n();
  if (!notice) {
    return null;
  }
  if (isSavedNotice(notice)) {
    return (
      <p role="status" className="rounded-xl bg-pine-soft px-3 py-2 text-sm text-pine">
        {t(SAVED_NOTICE_KEYS[notice.kind])}
      </p>
    );
  }
  if (notice.kind === "historyImported") {
    return (
      <p role="status" className="rounded-xl bg-pine-soft px-3 py-2 text-sm text-pine">
        {t("timeline.imported", { imported: notice.imported, skipped: notice.skipped })}
      </p>
    );
  }
  if (notice.kind === "imported") {
    return (
      <ImportNotice
        parsed={notice.report.parsed}
        inserted={notice.report.inserted}
        duplicates={notice.report.duplicatesSkipped}
        sourceName={notice.report.sourceName}
        skippedRows={notice.report.skippedRows ?? []}
      />
    );
  }
  const key: MessageKey = isErrorCode(notice.failure.code)
    ? `errors.${notice.failure.code}`
    : "errors.generic";
  const showDetail =
    notice.failure.detail.length > 0 &&
    (notice.failure.code === "invalid_csv" || notice.failure.code === "unreadable_file");
  return (
    <div role="alert" className="rounded-xl bg-clay-soft px-3 py-2 text-sm text-clay">
      <p>{t(key)}</p>
      {showDetail ? <p className="mt-1 font-mono text-xs">{notice.failure.detail}</p> : null}
      <button type="button" onClick={onRetry} className="mt-2 font-semibold underline">
        {t("common.retry")}
      </button>
    </div>
  );
}

function ledgerAccountCount(dashboard: Dashboard): number {
  return dashboard.accounts.length;
}

function monthlyUpdateOpen(points: import("./types").NetWorthSnapshot[]): boolean {
  const now = new Date();
  const prefix = `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}`;
  return !monthlyCheckins(points).some((point) => point.snapshotDate.startsWith(prefix));
}

function monthName(t: (key: MessageKey) => string, month: number): string {
  const keys = [
    "projection.month1",
    "projection.month2",
    "projection.month3",
    "projection.month4",
    "projection.month5",
    "projection.month6",
    "projection.month7",
    "projection.month8",
    "projection.month9",
    "projection.month10",
    "projection.month11",
    "projection.month12",
  ] as const;
  return t(keys[Math.max(0, Math.min(11, month - 1))] ?? "projection.month1");
}
