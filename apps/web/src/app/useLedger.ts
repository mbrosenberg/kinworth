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
  const undo = useUndo(session, notices, reload);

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

  /** Run one change without a word when it goes through. Resolves to false when it failed. */
  async function mutate(change: LedgerChange, refresh: Reload = reload) {
    const client = clientRef.current;
    if (!client) {
      return false;
    }
    try {
      await change(client);
      await refresh();
      setFailure(null);
      // A change that went through retires the error left by an earlier attempt.
      notices.setNotice((current) => (current?.kind === "error" ? null : current));
      return true;
    } catch (err) {
      showFailure(err);
      return false;
    }
  }

  /** Run a change and keep the buttons of the management screens disabled meanwhile. */
  function manage(change: LedgerChange) {
    setPending(true);
    return mutate(change).finally(() => setPending(false));
  }

  /** Like `manage`, but confirm the change with a notice. */
  async function confirmChange(change: LedgerChange, confirmation: Notice = { kind: "changed" }) {
    const client = clientRef.current;
    if (!client) {
      return false;
    }
    setPending(true);
    try {
      await change(client);
      await reload();
      setFailure(null);
      notices.setNotice(confirmation);
      return true;
    } catch (err) {
      showFailure(err);
      return false;
    } finally {
      setPending(false);
    }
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
    mutate,
    manage,
    confirmChange,
    undo,
  };
}
