import { useEffect, useRef, useState } from "react";

import { shouldReuseDepotFetch, type DepotFetchMark } from "../appReload";
import type { PillarAccountRow } from "../pillars";
import type { Dashboard, DepotHistory, DepotHistoryQuery } from "../types";
import type { Notices } from "./useNotice";
import type { Session } from "./useSession";

const FIRST_RANGE = "1Y";

export type Depot = ReturnType<typeof useDepotHistory>;

/** The depot chart of the history page. It is loaded only while that page is `shown`. */
export function useDepotHistory({
  session,
  notices,
  dashboard,
  person,
  shown,
}: {
  session: Session;
  notices: Notices;
  dashboard: Dashboard | null;
  person: number | null;
  shown: boolean;
}) {
  const [history, setHistory] = useState<DepotHistory | null>(null);
  const [filters, setFilters] = useState<DepotHistoryQuery>({
    range: FIRST_RANGE,
    category: "all",
    accountKey: null,
  });
  const [loading, setLoading] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const requestSeq = useRef(0);
  const fetchMark = useRef<DepotFetchMark | null>(null);

  function show(mark: DepotFetchMark, next: DepotHistory) {
    fetchMark.current = mark;
    setHistory(next);
  }

  // The chosen account may not belong to the next person.
  useEffect(() => {
    setFilters((current) => (current.accountKey === null ? current : { ...current, accountKey: null }));
  }, [person]);

  useEffect(() => {
    const client = session.clientRef.current;
    if (!client || dashboard === null || !shown) {
      return;
    }
    if (shouldReuseDepotFetch(fetchMark.current, dashboard, person, filters)) {
      return;
    }
    const requestId = requestSeq.current + 1;
    requestSeq.current = requestId;
    let cancelled = false;
    setLoading(true);
    void client
      .listDepotHistory({ ...filters, ownerId: person })
      .then((next) => {
        if (!cancelled && requestId === requestSeq.current) {
          show({ dashboard, person, filters }, next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled && requestId === requestSeq.current) {
          notices.showFailure(err);
        }
      })
      .finally(() => {
        if (!cancelled && requestId === requestSeq.current) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [shown, person, dashboard, filters]);

  async function refresh() {
    const client = session.clientRef.current;
    if (!client) {
      return;
    }
    setRefreshing(true);
    try {
      const requestId = requestSeq.current;
      const next = await client.refreshDepotHistory({ ...filters, ownerId: person });
      if (requestId === requestSeq.current) {
        setHistory(next);
      }
    } catch (err) {
      notices.showFailure(err);
    } finally {
      setRefreshing(false);
    }
  }

  function changeFilters(next: DepotHistoryQuery) {
    setFilters((current) =>
      current.range === next.range && current.category === next.category && current.accountKey === next.accountKey
        ? current
        : {
            range: next.range ?? current.range,
            category: next.category ?? current.category,
            accountKey: next.accountKey ?? null,
          },
    );
  }

  return {
    history,
    filters,
    query: { ...filters, ownerId: person },
    /** The filters a reload has to follow, or `null` while no page shows the depot. */
    shownFilters: shown ? filters : null,
    loading,
    refreshing,
    show,
    refresh,
    changeFilters,
  };
}

/** The depot chart inside the drawer of one broker account. */
export function useAccountDepot({
  session,
  notices,
  dashboard,
  accountRow,
}: {
  session: Session;
  notices: Notices;
  dashboard: Dashboard | null;
  accountRow: PillarAccountRow | null;
}) {
  const [history, setHistory] = useState<DepotHistory | null>(null);
  const [range, setRange] = useState(FIRST_RANGE);
  const [loading, setLoading] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const requestSeq = useRef(0);

  function queryFor(row: PillarAccountRow): DepotHistoryQuery {
    return { range, category: "all", accountKey: row.accountKey, ownerId: row.ownerId };
  }

  useEffect(() => {
    setRange(FIRST_RANGE);
    setHistory(null);
  }, [accountRow?.id]);

  useEffect(() => {
    const client = session.clientRef.current;
    if (
      !client ||
      dashboard === null ||
      accountRow === null ||
      accountRow.kind !== "broker" ||
      accountRow.bucket !== "investments"
    ) {
      return;
    }
    const requestId = requestSeq.current + 1;
    requestSeq.current = requestId;
    let cancelled = false;
    setLoading(true);
    void client
      .listDepotHistory(queryFor(accountRow))
      .then((next) => {
        if (!cancelled && requestId === requestSeq.current) {
          setHistory(next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled && requestId === requestSeq.current) {
          notices.showFailure(err);
        }
      })
      .finally(() => {
        if (!cancelled && requestId === requestSeq.current) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [accountRow, dashboard, range]);

  function refresh() {
    const client = session.clientRef.current;
    if (!client || !accountRow) {
      return;
    }
    const requestId = requestSeq.current + 1;
    requestSeq.current = requestId;
    setRefreshing(true);
    void client
      .refreshDepotHistory(queryFor(accountRow))
      .then((next) => {
        if (requestId === requestSeq.current) {
          setHistory(next);
        }
      })
      .catch((err: unknown) => {
        notices.showFailure(err);
      })
      .finally(() => {
        if (requestId === requestSeq.current) {
          setRefreshing(false);
        }
      });
  }

  function changeFilters(next: DepotHistoryQuery) {
    if (next.range) {
      setRange(next.range);
    }
  }

  return { history, queryFor, loading, refreshing, refresh, changeFilters };
}
