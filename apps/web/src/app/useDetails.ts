import { useEffect, useState } from "react";

import type { LedgerClient } from "../api";
import type { PillarAccountRow } from "../pillars";
import type { Dashboard, IsinAliasView, PositionDetail, PositionQuery } from "../types";
import type { Notices } from "./useNotice";
import type { Session } from "./useSession";

export type Details = ReturnType<typeof useDetails>;

/**
 * The open account and the open position. A position opens in the positions
 * list, or inside the drawer of an account.
 *
 * `accountRows` are all accounts of the chosen `person`, or `null` before the
 * book is loaded.
 */
export function useDetails({
  session,
  notices,
  accountRows,
  dashboard,
  person,
}: {
  session: Session;
  notices: Notices;
  accountRows: PillarAccountRow[] | null;
  dashboard: Dashboard | null;
  person: number | null;
}) {
  const [accountRow, setAccountRow] = useState<PillarAccountRow | null>(null);
  const [detail, setDetail] = useState<PositionDetail | null>(null);
  const [query, setQuery] = useState<PositionQuery | null>(null);
  const [fromAccount, setFromAccount] = useState(false);
  const [aliases, setAliases] = useState<IsinAliasView[]>([]);

  // Keep the open account in step with the book. Close it when it is gone.
  useEffect(() => {
    if (accountRow === null || accountRows === null) {
      return;
    }
    const next = accountRows.find((row) => row.id === accountRow.id);
    if (!next) {
      closeAccount();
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
  }, [accountRow, dashboard, person]);

  async function openPosition(next: PositionQuery, openedFromAccount = false) {
    const client = session.clientRef.current;
    if (!client) {
      return;
    }
    try {
      setFromAccount(openedFromAccount);
      setQuery(next);
      setDetail(await client.getPositionDetail(next));
      await loadAliases(client);
    } catch (err) {
      notices.showFailure(err);
    }
  }

  async function loadAliases(client: LedgerClient) {
    setAliases(await client.listIsinAliases());
  }

  /** Load the open position again after a change. */
  async function reloadPosition(client: LedgerClient) {
    if (query) {
      setDetail(await client.getPositionDetail(query));
    }
  }

  /** Follow the open position to the security that took its place. */
  async function moveToSuccessor(client: LedgerClient, instrument: string) {
    if (query) {
      const next = { ...query, instrument };
      setQuery(next);
      setDetail(await client.getPositionDetail(next));
    }
  }

  function clearPosition() {
    setDetail(null);
    setQuery(null);
  }

  /** Go back from the position to its account. */
  function closePosition() {
    clearPosition();
    setFromAccount(false);
  }

  function closeAccount() {
    setAccountRow(null);
    closePosition();
  }

  return {
    accountRow,
    openAccount: setAccountRow,
    closeAccount,
    detail,
    query,
    fromAccount,
    openPosition,
    reloadPosition,
    moveToSuccessor,
    clearPosition,
    closePosition,
    /** Hide a position that was just deleted. */
    hidePosition: () => setDetail(null),
    leaveAccountOrigin: () => setFromAccount(false),
    aliases,
    loadAliases,
  };
}
