import { useEffect, useRef, useState } from "react";

import { readFailure } from "../api";
import {
  fetchReloadBundle,
  shouldReuseHistoryFetch,
  type HistoryFetchMark,
  type ReloadBundle,
} from "../appReload";
import type { CashflowView, Dashboard, HistoryStatus, NetWorthSnapshot, WealthHistory } from "../types";
import type { Notices } from "./useNotice";
import type { Session } from "./useSession";

export type Book = ReturnType<typeof useBook>;

/** What was last loaded from the ledger. */
export function useBook() {
  const [dashboard, setDashboard] = useState<Dashboard | null>(null);
  const [cashflow, setCashflow] = useState<CashflowView | null>(null);
  const [history, setHistory] = useState<NetWorthSnapshot[]>([]);
  const [wealth, setWealth] = useState<WealthHistory>({ points: [], gaps: [] });
  const [historyStatus, setHistoryStatus] = useState<HistoryStatus | null>(null);
  const historyMark = useRef<HistoryFetchMark | null>(null);

  function showHistory(mark: HistoryFetchMark, points: NetWorthSnapshot[], daily: WealthHistory) {
    historyMark.current = mark;
    setHistory(points);
    setWealth(daily);
  }

  function show(bundle: ReloadBundle, person: number | null) {
    showHistory({ dashboard: bundle.dashboard, person }, bundle.history, bundle.wealth);
    setDashboard(bundle.dashboard);
    setCashflow(bundle.cashflow);
    setHistoryStatus(bundle.historyStatus);
  }

  return {
    dashboard,
    cashflow,
    history,
    wealth,
    historyStatus,
    historyMark,
    show,
    showHistory,
    showCashflow: setCashflow,
  };
}

/**
 * Load the book at page load, after a sign-in, and on retry. The history of the
 * chosen person comes along, so it is not loaded for the household first.
 */
export function useBookLoad(session: Session, book: Book, notices: Notices, person: number | null) {
  useEffect(() => {
    let cancelled = false;
    session
      .connect(() => cancelled)
      .then(async ({ client, signInNeeded }) => {
        if (signInNeeded) {
          return;
        }
        const load = async (owner: number | null) => {
          const bundle = await fetchReloadBundle(client, owner, null);
          if (!cancelled) {
            book.show(bundle, owner);
            notices.clearFailure();
          }
        };
        await load(person).catch((err: unknown) => {
          // The browser may remember somebody who was deleted since.
          if (person === null || readFailure(err).code !== "unknown_member") {
            throw err;
          }
          return load(null);
        });
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          notices.showFailure(err);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [session.connection]);
}

/** Load the history of the chosen person, unless the last reload brought it along. */
export function usePersonHistory(session: Session, book: Book, notices: Notices, person: number | null) {
  const { dashboard } = book;

  useEffect(() => {
    const client = session.clientRef.current;
    if (!client || dashboard === null) {
      return;
    }
    if (shouldReuseHistoryFetch(book.historyMark.current, dashboard, person)) {
      return;
    }
    let cancelled = false;
    void Promise.all([client.listHistory(person), client.listWealthHistory(person)])
      .then(([points, daily]) => {
        if (!cancelled) {
          book.showHistory({ dashboard, person }, points, daily);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          notices.showFailure(err);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [person, dashboard]);
}
