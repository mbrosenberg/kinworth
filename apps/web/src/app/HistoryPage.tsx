import { HistoryView } from "../components/HistoryView";
import { MonthlyUpdateCard } from "../components/MonthlyUpdateCard";
import { dashboardHasDepotTransactions, defaultHistorySeries } from "../depotChart";
import { useI18n } from "../i18n";
import { currentMonthName, monthlyUpdateOpen } from "../monthlyUpdate";
import type { WealthTotals } from "../pillars";
import type { Dashboard } from "../types";
import type { Book } from "./useBook";
import type { Depot } from "./useDepotHistory";
import type { LedgerJobs } from "./useLedgerJobs";
import { WealthSubpage } from "./WealthSubpage";

/** `dashboard` holds what the chosen person owns. */
export function HistoryPage({
  dashboard,
  totals,
  book,
  depot,
  jobs,
  editing,
  onBack,
}: {
  dashboard: Dashboard;
  totals: WealthTotals | null;
  book: Book;
  depot: Depot;
  /** `null` for someone who may only read. */
  jobs: LedgerJobs | null;
  /** Another change to the ledger is under way. */
  editing: boolean;
  onBack: () => void;
}) {
  const { t } = useI18n();
  return (
    <WealthSubpage title={t("wealthHome.historyPage")} onBack={onBack}>
      <HistoryView
        points={book.history}
        wealth={book.wealth}
        totals={totals}
        status={book.historyStatus}
        baseCurrency={dashboard.headline.baseCurrency}
        pendingMark={jobs?.savingMonth ?? false}
        pendingImport={jobs?.importingHistory ?? false}
        embedded
        initialSeries={defaultHistorySeries(
          book.wealth.points.length,
          dashboardHasDepotTransactions(dashboard.accounts),
        )}
        depot={depot.history}
        depotFilters={depot.query}
        depotLoading={depot.loading}
        depotRefreshing={depot.refreshing}
        onDepotFilters={depot.changeFilters}
        {...(jobs && {
          onRefreshDepot: () => void depot.refresh(),
          onImport: (csv) => void jobs.importHistoryCsv(csv),
          onMarkMonthly: () => void jobs.saveMonthlyUpdate([]),
        })}
      />
      {jobs ? (
        <MonthlyUpdateCard
          accounts={dashboard.accounts}
          members={dashboard.familyMembers}
          monthLabel={currentMonthName(t)}
          yearLabel={String(new Date().getFullYear())}
          pending={jobs.savingMonth || editing}
          monthlyOpen={monthlyUpdateOpen(book.history)}
          onSave={jobs.saveMonthlyUpdate}
        />
      ) : null}
    </WealthSubpage>
  );
}
