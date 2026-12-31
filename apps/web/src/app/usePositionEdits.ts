import { useState } from "react";

import type { LedgerClient } from "../api";
import { cryptoRowForQuery } from "../portfolio";
import type { Dashboard, PositionDetail } from "../types";
import type { LedgerEdits } from "./ledgerEdits";
import type { Details } from "./useDetails";
import type { Ledger, LedgerChange } from "./useLedger";
import type { Notice } from "./useNotice";

export type PositionEdits = ReturnType<typeof usePositionEdits>;

/** A coin is addressed by its symbol and a security by its ISIN. */
function instrumentRef(detail: PositionDetail) {
  return detail.kind === "crypto" ? { symbol: detail.instrument } : { isin: detail.instrument };
}

/** Changes to the open position. The book and the detail load again afterwards. */
export function usePositionEdits(ledger: Ledger, details: Details, edits: LedgerEdits) {
  const { clientRef, mutate, reload } = ledger;
  const [pendingTicker, setPendingTicker] = useState(false);
  const [pendingPrice, setPendingPrice] = useState(false);
  const [pendingAlias, setPendingAlias] = useState(false);

  /** The book comes first, so it is right even when the open position cannot be shown any more. */
  function edit(change: LedgerChange, notice: Notice, follow: (client: LedgerClient) => Promise<void>) {
    return mutate(
      change,
      async () => {
        await reload();
        const client = clientRef.current;
        if (client) {
          await follow(client);
        }
      },
      notice,
    );
  }

  function saveTicker(detail: PositionDetail, symbol: string, exchange: string, currency: string) {
    setPendingTicker(true);
    void edit(
      (client) => client.setInstrumentTicker({ isin: detail.instrument, symbol, exchange, currency }),
      { kind: "ticker" },
      details.reloadPosition,
    ).finally(() => setPendingTicker(false));
  }

  function savePrice(detail: PositionDetail, price: string, currency: string, date: string) {
    setPendingPrice(true);
    void edit(
      (client) => client.setManualPrice({ ...instrumentRef(detail), price, currency, date }),
      { kind: "price" },
      details.reloadPosition,
    ).finally(() => setPendingPrice(false));
  }

  function clearPrice(detail: PositionDetail) {
    setPendingPrice(true);
    void edit(
      (client) => client.clearManualPrice(instrumentRef(detail)),
      { kind: "priceCleared" },
      details.reloadPosition,
    ).finally(() => setPendingPrice(false));
  }

  function saveAlias(detail: PositionDetail, toIsin: string, note: string) {
    setPendingAlias(true);
    void edit(
      (client) => client.upsertIsinAlias({ fromIsin: detail.instrument, toIsin, note: note || null }),
      { kind: "alias" },
      async (client) => {
        await details.loadAliases(client);
        await details.moveToSuccessor(client, toIsin);
      },
    ).finally(() => setPendingAlias(false));
  }

  function deleteAlias(fromIsin: string) {
    setPendingAlias(true);
    void edit(
      (client) => client.deleteIsinAlias(fromIsin),
      { kind: "changed" },
      async (client) => {
        await details.loadAliases(client);
        await details.reloadPosition(client);
      },
    ).finally(() => setPendingAlias(false));
  }

  /** Delete the coin or the asset behind the position. */
  function deletePosition(detail: PositionDetail, dashboard: Dashboard) {
    if (detail.kind === "crypto") {
      const holding = cryptoRowForQuery(dashboard.crypto, details.query);
      if (holding) {
        void edits.deleteCoin(holding.id);
      }
    }
    if (detail.kind === "manual") {
      void edits.deleteManual(Number(detail.instrument));
    }
    details.clearPosition();
  }

  return {
    pendingTicker,
    pendingPrice,
    pendingAlias,
    saveTicker,
    savePrice,
    clearPrice,
    saveAlias,
    deleteAlias,
    deletePosition,
  };
}
