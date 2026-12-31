import { useState } from "react";

import { readFailure } from "../api";
import type { RefreshBanner } from "../refreshNotice";
import type { CommandFailure, ImportReport, RefreshReport } from "../types";

export type Notice =
  | { kind: "saved" }
  | { kind: "changed" }
  | { kind: "refreshed"; banner: RefreshBanner; report: RefreshReport }
  | { kind: "snapshot" }
  | { kind: "monthly" }
  | { kind: "historyImported"; imported: string; skipped: string }
  | { kind: "ticker" }
  | { kind: "price" }
  | { kind: "priceCleared" }
  | { kind: "alias" }
  | { kind: "imported"; report: ImportReport }
  | { kind: "undone" }
  /** The change is stored, but the page could not load the book again. */
  | { kind: "outdated" }
  | { kind: "error"; failure: CommandFailure };

export type Notices = ReturnType<typeof useNotice>;

/** The one message above the page: the outcome of the last action. */
export function useNotice() {
  const [notice, setNotice] = useState<Notice | null>(null);

  function showFailure(err: unknown) {
    setNotice({ kind: "error", failure: readFailure(err) });
  }

  /** Something went through, which retires the error left by an earlier attempt. */
  function clearFailure() {
    setNotice((current) => (current?.kind === "error" || current?.kind === "outdated" ? null : current));
  }

  return { notice, setNotice, showFailure, clearFailure };
}
