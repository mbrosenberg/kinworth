import { useEffect, useState } from "react";

import { useI18n } from "../i18n";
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

  useEffect(() => {
    if (dashboard === null) {
      return;
    }
    const brokers = dashboard.accounts.filter((account) => account.kind === "broker");
    if (brokers.length === 0) {
      return;
    }
    if (!brokers.some((account) => account.key === accountKey)) {
      setAccountKey(brokers[0].key);
    }
  }, [dashboard, accountKey]);

  function resolve(preferred: BrokerAccountKey = accountKey): BrokerAccountKey {
    const brokers = (dashboard?.accounts ?? []).filter((account) => account.kind === "broker");
    if (brokers.some((account) => account.key === preferred)) {
      return preferred;
    }
    return brokers[0]?.key ?? preferred;
  }

  return { accountKey, setAccountKey, resolve };
}

/** The import of a broker export: choose a file, look at the preview, then confirm. */
export function useCsvImport({ clientRef, notices, reload, mutate }: Ledger, account: ImportAccount) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [file, setFile] = useState<File | null>(null);
  const [preview, setPreview] = useState<ImportPreview | null>(null);
  const [previewing, setPreviewing] = useState(false);
  const [pending, setPending] = useState(false);

  /** Open the drawer, with the account already chosen when there is one. */
  function show(accountKey?: BrokerAccountKey) {
    if (accountKey !== undefined) {
      account.setAccountKey(accountKey);
    }
    setOpen(true);
  }

  async function previewFile(next?: File, accountKey = account.accountKey) {
    const client = clientRef.current;
    if (!client || !next) {
      return;
    }
    setFile(next);
    setPreviewing(true);
    try {
      setPreview(await client.previewCsv(account.resolve(accountKey), t("import.fileFilter"), next));
    } catch (err) {
      setPreview(null);
      notices.showFailure(err);
    } finally {
      setPreviewing(false);
    }
  }

  function chooseAccount(accountKey: BrokerAccountKey) {
    account.setAccountKey(accountKey);
    if (file) {
      void previewFile(file, accountKey);
    }
  }

  function createAccount(input: AccountInput) {
    void mutate(async (client) => {
      const created = await client.createAccount(input);
      account.setAccountKey(created.key);
    });
  }

  async function confirm() {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    setPending(true);
    try {
      const report = await client.importCsv(account.resolve(), t("import.fileFilter"), file);
      if (report) {
        await reload();
        notices.setNotice({ kind: "imported", report });
        close();
      }
    } catch (err) {
      notices.showFailure(err);
    } finally {
      setPending(false);
    }
  }

  function cancelPreview() {
    setPreview(null);
    setFile(null);
  }

  function close() {
    setOpen(false);
    cancelPreview();
  }

  return {
    accountKey: account.accountKey,
    open,
    file,
    preview,
    previewing,
    pending,
    show,
    previewFile,
    chooseAccount,
    createAccount,
    confirm,
    cancelPreview,
    close,
  };
}
