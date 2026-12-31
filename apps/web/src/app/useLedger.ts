import { useState } from "react";

import { readFailure, type LedgerClient } from "../api";
import { fetchReloadBundle, type Reload } from "../appReload";
import type { CommandFailure } from "../types";
import type { Book } from "./useBook";
import type { Depot } from "./useDepotHistory";
import type { Notice, Notices } from "./useNotice";
import type { Session } from "./useSession";
import { useUndo } from "./useUndo";

/** One write to the ledger. */
export interface LedgerChange {
  (client: LedgerClient): Promise<unknown>;
}

export type Ledger = ReturnType<typeof useLedger>;

/** Write to the ledger, then show what the change made of the book. */
export function useLedger({
  session,
  notices,
  book,
  depot,
  person,
}: {
  session: Session;
  notices: Notices;
  book: Book;
  depot: Depot;
  person: number | null;
}) {
  const { clientRef } = session;
  const [pending, setPending] = useState(false);
  const [failure, setFailure] = useState<CommandFailure | null>(null);
  const undo = useUndo(session, notices, reload, showChange);

  async function reload() {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    const filters = depot.shownFilters;
    const bundle = await fetchReloadBundle(client, person, filters);
    book.show(bundle, person);
    if (filters !== null && bundle.depotHistory !== null) {
      depot.show({ dashboard: bundle.dashboard, person, filters }, bundle.depotHistory);
    }
  }

  /** Income, expenses, savings, taxes, and their categories change nothing else. */
  async function reloadCashflow() {
    const client = clientRef.current;
    if (client) {
      book.showCashflow(await client.loadCashflow());
    }
  }

  function showFailure(err: unknown) {
    const next = readFailure(err);
    setFailure(next);
    notices.setNotice({ kind: "error", failure: next });
  }

  /** Read something from the ledger that a component waits for itself. */
  function ask<T>(question: (client: LedgerClient) => Promise<T>): Promise<T> {
    const client = clientRef.current;
    return client ? question(client) : Promise.reject({ code: "unavailable", detail: "" });
  }

  /**
   * Show the book after a change that is stored. A failure here is told apart
   * from a failed change, because nobody should enter the change again.
   */
  async function showChange(refresh: Reload = reload, confirmation?: Notice) {
    setFailure(null);
    try {
      await refresh();
    } catch {
      notices.setNotice({ kind: "outdated" });
      return;
    }
    if (confirmation) {
      notices.setNotice(confirmation);
    } else {
      notices.clearFailure();
    }
  }

  /** Run one change. Resolves to false when it failed. Without a confirmation, success shows no notice. */
  async function mutate(change: LedgerChange, refresh?: Reload, confirmation?: Notice) {
    const client = clientRef.current;
    if (!client) {
      return false;
    }
    try {
      await change(client);
    } catch (err) {
      showFailure(err);
      return false;
    }
    await showChange(refresh, confirmation);
    return true;
  }

  /** Run a change and keep the buttons of the management screens disabled meanwhile. */
  function manage(change: LedgerChange, confirmation?: Notice) {
    setPending(true);
    return mutate(change, reload, confirmation).finally(() => setPending(false));
  }

  /** Like `manage`, but confirm the change with a notice. */
  function confirmChange(change: LedgerChange, confirmation: Notice = { kind: "changed" }) {
    return manage(change, confirmation);
  }

  return {
    clientRef,
    notices,
    pending,
    failure,
    clearFailure: () => setFailure(null),
    reload,
    reloadCashflow,
    ask,
    showChange,
    mutate,
    manage,
    confirmChange,
    undo,
  };
}
