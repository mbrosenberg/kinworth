import { useEffect, useRef, useState } from "react";

import {
  FREE_ASSETS_ACCOUNT,
  type AccountInput,
  type BrokerAccountKey,
  type Dashboard,
  type ImportPreview,
} from "../types";
import type { Ledger } from "./useLedger";

export type ImportAccount = ReturnType<typeof useImportAccount>;
export type CsvImport = ReturnType<typeof useCsvImport>;

/** The broker account that receives an import. It falls back to the first one there is. */
export function useImportAccount(dashboard: Dashboard | null) {
  const [accountKey, setAccountKey] = useState<BrokerAccountKey>(FREE_ASSETS_ACCOUNT);
  /** A depot that was just created. It is selected once a dashboard contains it. */
  const [awaited, setAwaited] = useState<BrokerAccountKey | null>(null);

  function choose(key: BrokerAccountKey) {
    setAccountKey(key);
    setAwaited(null);
  }

  useEffect(() => {
    if (dashboard === null) {
      return;
    }
    const brokers = dashboard.accounts.filter((account) => account.kind === "broker");
    if (awaited !== null && brokers.some((account) => account.key === awaited)) {
      choose(awaited);
      return;
    }
    if (brokers.length === 0) {
      return;
    }
    if (!brokers.some((account) => account.key === accountKey)) {
      setAccountKey(brokers[0].key);
    }
  }, [dashboard, accountKey, awaited]);

  function resolve(): BrokerAccountKey {
    const brokers = (dashboard?.accounts ?? []).filter((account) => account.kind === "broker");
    if (brokers.some((account) => account.key === accountKey)) {
      return accountKey;
    }
    return brokers[0]?.key ?? accountKey;
  }

  return {
    resolve,
    choose,
    expect: setAwaited,
    waiting: awaited !== null,
    forget: () => setAwaited(null),
  };
}

/** The import of a broker export: choose a file, look at the preview, then confirm. */
export function useCsvImport({ clientRef, notices, reload, showChange, mutate }: Ledger, account: ImportAccount) {
  const [open, setOpen] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [pending, setPending] = useState(false);
  const [creating, setCreating] = useState(false);
  // False once the drawer was opened for another depot while the new one was being created.
  const followCreated = useRef(false);

  // The depot that is selected, and that receives the file.
  const target = account.resolve();
  // Until the new depot is selected, the panel still shows the depot before. Nothing may go there.
  const awaitingAccount = creating || account.waiting;

  // Look at the file again when the depot changes. An answer for the depot before is dropped.
  useEffect(() => {
    const client = clientRef.current;
    setPreview(null);
    setPreviewing(client !== null && file !== null);
    if (!client || !file) {
      return;
    }
    let cancelled = false;
    client
      .previewCsv(target, file)
      .then((next) => {
        if (!cancelled) {
          setPreview(next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          notices.showFailure(err);
        }
      })
      .finally(() => {
        if (!cancelled) {
          setPreviewing(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [file, target]);

  /**
   * Open the drawer, with the account already chosen when there is one. It no longer
   * waits for a new depot that the last reload did not bring, so it can be used again.
   */
  function show(accountKey?: BrokerAccountKey) {
    if (accountKey !== undefined) {
      followCreated.current = false;
      account.choose(accountKey);
    } else if (!creating) {
      account.forget();
    }
    setOpen(true);
  }

  function createAccount(input: AccountInput) {
    if (pending || awaitingAccount) {
      return;
    }
    followCreated.current = true;
    setCreating(true);
    let created: BrokerAccountKey | null = null;
    void mutate(
      async (client) => {
        created = (await client.createAccount(input)).key;
        if (followCreated.current) {
          account.expect(created);
        }
      },
      // When the reload fails, the new depot stays expected until a later one brings it.
      async () => {
        await reload();
        if (created !== null && followCreated.current) {
          account.choose(created);
        }
      },
    ).finally(() => setCreating(false));
  }

  async function confirm() {
    const client = clientRef.current;
    if (!client || awaitingAccount) {
      return;
    }
    setPending(true);
    try {
      const report = await client.importCsv(target, file);
      if (report) {
        await showChange(reload, { kind: "imported", report });
        close();
      }
    } catch (err) {
      notices.showFailure(err);
    } finally {
      setPending(false);
    }
  }

  function cancelPreview() {
    setFile(null);
  }

  function close() {
    setOpen(false);
    cancelPreview();
  }

  return {
    accountKey: target,
    open,
    file,
    preview,
    previewing,
    pending,
    awaitingAccount,
    show,
    chooseFile: setFile,
    chooseAccount: account.choose,
    createAccount,
    confirm,
    cancelPreview,
    close,
  };
}
