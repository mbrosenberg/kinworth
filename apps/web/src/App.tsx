import { useState } from "react";

import { CashflowDrawers } from "./app/CashflowDrawers";
import { CashflowPage } from "./app/CashflowPage";
import { ExportDrawer } from "./app/ExportDrawer";
import { HistoryPage } from "./app/HistoryPage";
import { ImportDrawer } from "./app/ImportDrawer";
import { LedgerDrawer } from "./app/LedgerDrawer";
import { ledgerEdits } from "./app/ledgerEdits";
import { NoticeBanner } from "./app/NoticeBanner";
import { OpenPosition } from "./app/OpenPosition";
import { AnalysisPage } from "./app/AnalysisPage";
import { useAnalysis } from "./app/useAnalysis";
import { PlanningPage } from "./app/PlanningPage";
import { SignInScreen } from "./app/SignInScreen";
import { useAccountDepot, useDepotHistory } from "./app/useDepotHistory";
import { useBook, useBookLoad, usePersonHistory } from "./app/useBook";
import { useCashflowEdits } from "./app/useCashflowEdits";
import { useCsvImport, useImportAccount } from "./app/useCsvImport";
import { useDetails } from "./app/useDetails";
import { useLedger } from "./app/useLedger";
import { useLedgerJobs } from "./app/useLedgerJobs";
import { useNavigation } from "./app/useNavigation";
import { useNotice } from "./app/useNotice";
import { useOpenPage } from "./app/useOpenPage";
import { usePasswordChange } from "./app/usePasswordChange";
import { usePersonFilter } from "./app/usePersonFilter";
import { usePlanning } from "./app/usePlanning";
import { usePositionEdits } from "./app/usePositionEdits";
import { useSession, type Session } from "./app/useSession";
import { WealthSubpage } from "./app/WealthSubpage";
import { AccountDrawer } from "./components/AccountDrawer";
import { BottomNav } from "./components/BottomNav";
import { ChangePasswordCard } from "./components/ChangePasswordCard";
import { EmptyState } from "./components/EmptyState";
import { Header, type DashboardView } from "./components/Header";
import { ManageHub } from "./components/ManageHub";
import { ManualItemsPanel } from "./components/ManualItemsPanel";
import { MortgageBoard } from "./components/MortgageBoard";
import { PillarDrilldown } from "./components/PillarDrilldown";
import { PositionsView } from "./components/PositionsView";
import { QuoteStatusBanners } from "./components/QuoteStatusBanners";
import { SettingsPage } from "./components/SettingsPage";
import { UndoToast } from "./components/UndoToast";
import { WealthHome } from "./components/WealthHome";
import { useI18n } from "./i18n";
import { currentMonthName, monthlyUpdateOpen } from "./monthlyUpdate";
import { groupPillars, positionQuery, wealthTotals } from "./pillars";
import { readOwnHorizon, writeOwnHorizon } from "./projectionAssumptions";
import type { Dashboard } from "./types";

export function App() {
  const session = useSession();
  return session.step === null ? <SignedInApp session={session} /> : <SignInScreen session={session} />;
}

/**
 * The app behind the sign-in card. It starts anew with each session, so nobody
 * finds the open pages, forms, or notices of the person before. `useOpenPage`
 * brings the same person back to their page.
 */
function SignedInApp({ session }: { session: Session }) {
  const { t } = useI18n();
  const [manageOpen, setManageOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [assumptionsOpen, setAssumptionsOpen] = useState(false);
  const nav = useNavigation();
  const { view, wealthPane, setWealthPane } = nav;
  useOpenPage(session, nav);
  const passwordChange = usePasswordChange();
  const notices = useNotice();
  const { notice, setNotice } = notices;

  // The hooks below run their effects in this order: settle the person, load the
  // book, then follow it with the import account and the open details.
  const book = useBook();
  const { dashboard, cashflow } = book;
  const { person, visibleDashboard, changePerson } = usePersonFilter(dashboard);
  useBookLoad(session, book, notices, person);
  const importAccount = useImportAccount(dashboard);
  const totals = visibleDashboard === null ? null : wealthTotals(visibleDashboard);
  const accountRows =
    visibleDashboard === null
      ? null
      : groupPillars(visibleDashboard).flatMap((group) => [...group.cash, ...group.investments]);
  const details = useDetails({ session, notices, accountRows, dashboard, person });
  const { accountRow, detail } = details;
  usePersonHistory(session, book, notices, person);
  const depotShown = view === "wealth" && wealthPane === "history";
  const depot = useDepotHistory({ session, notices, dashboard, person, shown: depotShown });
  const accountDepot = useAccountDepot({ session, notices, dashboard, accountRow });

  const ledger = useLedger({ session, notices, book, depot, person });
  const { undo } = ledger;
  const edits = ledgerEdits(ledger, dashboard);
  const jobs = useLedgerJobs(ledger);
  const csvImport = useCsvImport(ledger, importAccount);
  const cashflowEdits = useCashflowEdits(ledger, cashflow);
  const analysis = useAnalysis(ledger, dashboard, person, view === "wealth" && wealthPane === "analysis");
  const planning = usePlanning(ledger, dashboard, view === "planning");
  const positionEdits = usePositionEdits(ledger, details, edits);

  // A viewer gets no actions that change something. The views leave out what
  // they are not handed, and the server refuses it either way.
  const { canEdit } = session;

  /** Switch the main tab and close leftover position or account overlays. */
  function navigateToView(next: DashboardView) {
    nav.showView(next);
    details.closeAccount();
  }

  /** The account hub opens without an error left over from earlier. */
  function openManage() {
    ledger.clearFailure();
    nav.setManageHubOpen(true);
    const client = session.clientRef.current;
    if (client) {
      void details.loadAliases(client).catch(() => undefined);
    }
  }

  function openManageEditor() {
    ledger.clearFailure();
    setManageOpen(true);
  }

  /** Leave an open account or position detail for the account hub, so the hub is not hidden behind it. */
  function manageFromDetail() {
    details.closeAccount();
    openManage();
  }

  function renderOpenPosition(onDeleted: () => void, onBack?: () => void) {
    return detail && dashboard ? (
      <OpenPosition
        detail={detail}
        dashboard={dashboard}
        aliases={details.aliases}
        edits={canEdit ? positionEdits : null}
        onManage={manageFromDetail}
        onDeleted={onDeleted}
        onBack={onBack}
      />
    ) : null;
  }

  function renderWealth(dashboard: Dashboard, visibleDashboard: Dashboard) {
    if (wealthPane === "positions") {
      return (
        <PositionsView
          dashboard={visibleDashboard}
          detail={detail}
          expandedId={nav.expandedPositionId}
          accountKey={nav.positionsAccountKey}
          onBack={() => {
            nav.closePositions();
            details.clearPosition();
          }}
          onExpand={(row) => {
            nav.setExpandedPositionId(row?.id ?? null);
            if (row) {
              void details.openPosition(positionQuery(row));
            } else {
              details.clearPosition();
            }
          }}
          detailPanel={details.fromAccount ? null : renderOpenPosition(() => nav.setExpandedPositionId(null))}
        />
      );
    }
    if (wealthPane === "manuals") {
      return (
        <WealthSubpage title={t("manageHub.manualsTitle")} onBack={() => setWealthPane("home")}>
          <p className="text-sm text-muted">{t("manageHub.manualsPageHint")}</p>
          <ManualItemsPanel
            members={dashboard.familyMembers}
            manuals={dashboard.manuals}
            pending={ledger.pending}
            onCreateManual={edits.createManual}
            onUpdateManual={(id, input) => void edits.updateManual(id, input)}
            onDeleteManual={(id) => void edits.deleteManual(id)}
          />
        </WealthSubpage>
      );
    }
    if (wealthPane === "history") {
      return (
        <HistoryPage
          dashboard={visibleDashboard}
          totals={totals}
          book={book}
          depot={depot}
          jobs={canEdit ? jobs : null}
          editing={ledger.pending}
          onBack={() => setWealthPane("home")}
        />
      );
    }
    if (wealthPane === "analysis") {
      return (
        <AnalysisPage
          dashboard={visibleDashboard}
          analysis={analysis}
          canEdit={canEdit}
          onBack={() => setWealthPane("home")}
        />
      );
    }
    if (!totals) {
      return null;
    }
    if (wealthPane !== "home") {
      return (
        <PillarDrilldown
          dashboard={visibleDashboard}
          bucket={wealthPane}
          members={dashboard.familyMembers}
          onBack={() => setWealthPane("home")}
          onOpenAccount={details.openAccount}
          onOpenPositions={(accountKey) => nav.openPositions(accountKey ?? null)}
          onImport={canEdit ? csvImport.show : undefined}
        />
      );
    }
    return (
      <WealthHome
        dashboard={visibleDashboard}
        totals={totals}
        wealth={book.wealth}
        monthlyOpen={canEdit && monthlyUpdateOpen(book.history)}
        monthLabel={currentMonthName(t)}
        onOpenBucket={setWealthPane}
        onOpenPositions={() => nav.openPositions(null)}
        onOpenAnalysis={() => setWealthPane("analysis")}
        onOpenHistory={() => setWealthPane("history")}
        {...(canEdit && {
          onImport: () => csvImport.show(),
          onManual: () => setWealthPane("manuals"),
          onMonthly: () => setWealthPane("history"),
        })}
      />
    );
  }

  // The wrapper stays the same element across the tabs. It must not start its
  // entry animation again on every switch.
  function renderView(dashboard: Dashboard, visibleDashboard: Dashboard) {
    return (
      <div className="view-swap flex min-w-0 flex-col gap-4">
        {view === "mortgage" ? (
          <MortgageBoard
            key={person ?? "all"}
            dashboard={dashboard}
            cashflow={cashflow}
            personFilter={person}
            assumptionsOpen={assumptionsOpen}
            onAssumptionsOpen={setAssumptionsOpen}
          />
        ) : view === "planning" ? (
          <PlanningPage
            planning={planning}
            canEdit={canEdit}
            dashboard={dashboard}
            cashflow={cashflow}
            personFilter={person}
            assumptionsOpen={assumptionsOpen}
            onAssumptionsOpen={setAssumptionsOpen}
            loadHorizon={async () => {
              const own = canEdit ? null : readOwnHorizon();
              return own ?? session.clientRef.current?.loadProjectionHorizon() ?? { horizonYears: 5, persisted: false };
            }}
            saveHorizon={async (horizonYears) => {
              if (canEdit) {
                await session.clientRef.current?.saveProjectionHorizon(horizonYears);
              } else {
                writeOwnHorizon(horizonYears);
              }
            }}
          />
        ) : view === "cashflow" && cashflow ? (
          <CashflowPage cashflow={cashflow} personFilter={person} edits={canEdit ? cashflowEdits : null} />
        ) : (
          <>
            {visibleDashboard.accounts.length === 0 ? <EmptyState kind="ledger" canEdit={canEdit} onCreate={canEdit ? openManage : undefined} /> : null}
            {renderWealth(dashboard, visibleDashboard)}
            {!visibleDashboard.hasTransactions ? <EmptyState canEdit={canEdit} /> : null}
          </>
        )}
      </div>
    );
  }

  const ready = dashboard !== null && visibleDashboard !== null && dashboard.scope === null;
  const lockVault = session.canLock ? () => void session.lockNow().catch(notices.showFailure) : undefined;

  return (
    <div className="mx-auto flex min-h-dvh min-w-0 max-w-[1280px] flex-col gap-4 overflow-x-hidden py-4 pb-[calc(5.75rem+env(safe-area-inset-bottom))] pl-[max(0.75rem,env(safe-area-inset-left))] pr-[max(0.75rem,env(safe-area-inset-right))] md:px-5 md:pb-4">
      <Header
        view={view}
        members={dashboard?.familyMembers ?? []}
        personFilter={person}
        pendingRefresh={jobs.refreshing}
        lastMarketRefreshAt={dashboard?.lastMarketRefreshAt ?? null}
        cachedQuoteCount={dashboard?.cachedQuoteCount ?? 0}
        fallbackQuoteCount={dashboard?.fallbackQuoteCount ?? 0}
        onView={navigateToView}
        onPersonFilter={changePerson}
        onRefresh={canEdit ? () => void jobs.refreshMarket() : undefined}
        onManage={canEdit ? openManage : undefined}
        onExport={session.preview ? undefined : () => setExportOpen(true)}
        onSettings={session.isAdmin ? () => navigateToView("settings") : undefined}
        onLogout={session.canSignOut ? () => void session.signOut().catch(notices.showFailure) : undefined}
        onLockVault={lockVault}
        user={session.user}
      />
      {passwordChange.open ? (
        <ChangePasswordCard
          pending={passwordChange.pending}
          error={passwordChange.error}
          onSubmit={(currentPassword, newPassword) => void passwordChange.submit(currentPassword, newPassword)}
          onCancel={passwordChange.cancel}
        />
      ) : null}
      {session.preview ? (
        <p className="rounded-xl bg-sand px-3 py-2 text-sm text-gold" role="status">
          {t("preview.banner")}
        </p>
      ) : null}
      <QuoteStatusBanners
        refresh={notice?.kind === "refreshed" ? { banner: notice.banner, report: notice.report } : null}
        unpricedCount={ready && view === "wealth" ? visibleDashboard.unpricedOpenCount : 0}
        canEdit={canEdit}
        onDismissRefresh={() => setNotice(null)}
      />
      <NoticeBanner notice={notice?.kind === "refreshed" ? null : notice} onRetry={session.reconnect} />
      {ready && nav.manageHubOpen ? (
        <ManageHub
          members={dashboard.familyMembers}
          accounts={dashboard.accounts}
          manuals={dashboard.manuals}
          aliases={details.aliases}
          unpricedCount={dashboard.unpricedOpenCount}
          lastMarketRefreshAt={dashboard.lastMarketRefreshAt ?? null}
          lastImportAt={book.historyStatus?.lastImportAt ?? null}
          preview={session.preview}
          onClose={() => nav.setManageHubOpen(false)}
          onOpenAccounts={openManageEditor}
          onImport={() => csvImport.show()}
          onOpenManuals={() => {
            navigateToView("wealth");
            setWealthPane("manuals");
          }}
          onOpenQuotes={openManageEditor}
          onOpenMembers={openManageEditor}
          onRefresh={() => void jobs.refreshMarket()}
          onLockVault={lockVault}
          onChangePassword={session.canLock ? passwordChange.show : undefined}
        />
      ) : view === "settings" && session.isAdmin ? (
        <SettingsPage
          vaultUnlocked={session.vaultState === "unlocked"}
          onKeySwitched={session.keySwitched}
          onChangePassword={session.vaultKeyMode === "local_password" ? passwordChange.show : undefined}
        />
      ) : ready ? (
        renderView(dashboard, visibleDashboard)
      ) : (
        <p className="text-sm text-muted">{t("common.loading")}</p>
      )}
      <LedgerDrawer
        open={manageOpen}
        onClose={() => setManageOpen(false)}
        dashboard={dashboard}
        ledger={ledger}
        edits={edits}
        onImportAccount={(accountKey) => {
          setManageOpen(false);
          csvImport.show(accountKey);
        }}
        onOpenAccountPositions={(accountKey) => {
          const row = accountRows?.find((item) => item.accountKey === accountKey && item.bucket === "investments");
          if (row) {
            setManageOpen(false);
            details.openAccount(row);
          }
        }}
      />
      <CashflowDrawers cashflow={cashflow} edits={cashflowEdits} />
      <ImportDrawer csvImport={csvImport} dashboard={dashboard} />
      <ExportDrawer open={exportOpen} onClose={() => setExportOpen(false)} dashboard={dashboard} />
      {accountRow && visibleDashboard ? (
        <AccountDrawer
          dashboard={visibleDashboard}
          row={accountRow}
          members={visibleDashboard.familyMembers}
          totalWealth={totals?.totalWealth ?? null}
          depot={accountDepot.history}
          depotFilters={accountDepot.queryFor(accountRow)}
          depotLoading={accountDepot.loading}
          depotRefreshing={accountDepot.refreshing}
          pendingPillar2={ledger.pending}
          onDepotFilters={accountDepot.changeFilters}
          {...(canEdit && {
            onRefreshDepot: accountDepot.refresh,
            onSavePillar2Entry: edits.savePillar2Entry,
            onDeletePillar2Entry: (accountKey, year) => void edits.deletePillar2Entry(accountKey, year),
            onManage: manageFromDetail,
          })}
          onClose={details.closeAccount}
          onBack={details.closePosition}
          onOpenPosition={(position) => void details.openPosition(positionQuery(position), true)}
        >
          {details.fromAccount ? renderOpenPosition(details.leaveAccountOrigin, details.closePosition) : null}
        </AccountDrawer>
      ) : null}
      <BottomNav view={view} onView={navigateToView} isAdmin={session.isAdmin} />
      {undo.current ? (
        <UndoToast
          toastId={undo.current.id}
          kind={undo.current.kind}
          pending={undo.pending}
          error={undo.failed}
          onUndo={() => void undo.undo()}
          onDismiss={undo.dismiss}
        />
      ) : null}
    </div>
  );
}
