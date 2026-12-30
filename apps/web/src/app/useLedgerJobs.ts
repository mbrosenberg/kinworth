import { useState } from "react";

import type { MonthlyEntry } from "../monthlyUpdate";
import { classifyRefresh } from "../refreshNotice";
import type { Ledger } from "./useLedger";

export type LedgerJobs = ReturnType<typeof useLedgerJobs>;

/** Longer runs over the whole ledger. Each one blocks only its own button. */
export function useLedgerJobs({ clientRef, notices, reload }: Ledger) {
  const [refreshing, setRefreshing] = useState(false);
  const [savingMonth, setSavingMonth] = useState(false);
  const [importingHistory, setImportingHistory] = useState(false);

  async function refreshMarket() {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    setRefreshing(true);
    try {
      const report = await client.refreshPrices();
      await reload();
      notices.setNotice({ kind: "refreshed", banner: classifyRefresh(report), report });
    } catch (err) {
      notices.showFailure(err);
    } finally {
      setRefreshing(false);
    }
  }

  /**
   * Save the entries, then mark the month as done. Without entries it only
   * marks the month. A failed entry leaves the month open.
   */
  async function saveMonthlyUpdate(entries: MonthlyEntry[]) {
    const client = clientRef.current;
    if (!client) {
      return false;
    }
    setSavingMonth(true);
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
      notices.setNotice({ kind: "monthly" });
      return true;
    } catch (err) {
      // Entries before the failed one are stored, so show them.
      await reload().catch(() => undefined);
      notices.showFailure(err);
      return false;
    } finally {
      setSavingMonth(false);
    }
  }

  async function importHistoryCsv(csv: string) {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    setImportingHistory(true);
    try {
      const report = await client.importHistory(csv);
      await reload();
      notices.setNotice({
        kind: "historyImported",
        imported: String(report.imported),
        skipped: String(report.skipped),
      });
    } catch (err) {
      notices.showFailure(err);
    } finally {
      setImportingHistory(false);
    }
  }

  return { refreshing, refreshMarket, savingMonth, saveMonthlyUpdate, importingHistory, importHistoryCsv };
}
