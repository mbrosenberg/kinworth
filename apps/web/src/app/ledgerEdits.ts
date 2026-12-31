import type { CashEntry, CryptoInput, Dashboard, ManualItemInput } from "../types";
import { cryptoToInput, isZeroAmount, manualToInput, previousCashAmount } from "../undo";
import type { Ledger } from "./useLedger";

export type LedgerEdits = ReturnType<typeof ledgerEdits>;

/** Changes to accounts, coins, and other assets that can be taken back afterwards. */
export function ledgerEdits(ledger: Ledger, dashboard: Dashboard | null) {
  const { undo } = ledger;

  async function saveCash(accountKey: string, currency: string, amount: string) {
    const previousAmount = previousCashAmount(dashboard?.accounts ?? [], accountKey, currency);
    const ok = await ledger.confirmChange((client) => client.setAccountCash(accountKey, currency, amount), {
      kind: "saved",
    });
    if (ok && (previousAmount !== "0" || isZeroAmount(amount))) {
      undo.offer({
        kind: isZeroAmount(amount) ? "deleted" : "saved",
        action: { type: "cash", accountKey, currency, previousAmount },
      });
    }
  }

  async function deleteCashEntry(accountKey: string, entry: CashEntry) {
    const ok = await ledger.confirmChange((client) =>
      client.deleteCashEntry(accountKey, entry.currency, entry.validFrom),
    );
    if (ok) {
      undo.offer({ kind: "deleted", action: { type: "cashEntry", accountKey, previous: entry } });
    }
  }

  function savePillar2Entry(accountKey: string, year: number, valueChf: string) {
    void ledger.confirmChange((client) => client.upsertPillar2Entry(accountKey, year, valueChf));
  }

  async function deletePillar2Entry(accountKey: string, year: number) {
    const account = dashboard?.accounts.find((item) => item.key === accountKey);
    // The server takes no yearly value for a depot, so one that is deleted there cannot come back.
    const previous =
      account?.kind === "cash" ? account.pillar2Entries?.find((entry) => entry.year === year) : undefined;
    const ok = await ledger.confirmChange((client) => client.deletePillar2Entry(accountKey, year));
    if (ok && previous) {
      undo.offer({
        kind: "deleted",
        action: { type: "pillar2Entry", accountKey, year, previousChf: previous.valueChf },
      });
    }
  }

  async function updateCoin(id: number, input: CryptoInput) {
    const previous = dashboard?.crypto.find((row) => row.id === id);
    const ok = await ledger.manage((client) => client.updateCrypto(id, input));
    if (ok && previous) {
      undo.offer({ kind: "saved", action: { type: "cryptoUpdate", id, previous: cryptoToInput(previous) } });
    }
  }

  async function deleteCoin(id: number) {
    const previous = dashboard?.crypto.find((row) => row.id === id);
    const ok = await ledger.mutate((client) => client.deleteCrypto(id));
    if (ok && previous) {
      undo.offer({ kind: "deleted", action: { type: "cryptoDelete", previous: cryptoToInput(previous) } });
    }
  }

  function createManual(input: ManualItemInput) {
    void ledger.manage((client) => client.createManualItem(input));
  }

  async function updateManual(id: number, input: ManualItemInput) {
    const previous = dashboard?.manuals.find((row) => row.id === id);
    const ok = await ledger.manage((client) => client.updateManualItem(id, input));
    if (ok && previous) {
      undo.offer({ kind: "saved", action: { type: "manualUpdate", id, previous: manualToInput(previous) } });
    }
  }

  async function deleteManual(id: number) {
    const previous = dashboard?.manuals.find((row) => row.id === id);
    const ok = await ledger.mutate((client) => client.deleteManualItem(id));
    if (ok && previous) {
      undo.offer({ kind: "deleted", action: { type: "manualDelete", previous: manualToInput(previous) } });
    }
  }

  return {
    saveCash,
    deleteCashEntry,
    savePillar2Entry,
    deletePillar2Entry,
    updateCoin,
    deleteCoin,
    createManual,
    updateManual,
    deleteManual,
  };
}
