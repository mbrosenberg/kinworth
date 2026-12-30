import { useState } from "react";

import { cryptoRowForQuery } from "../portfolio";
import type { Dashboard, PositionDetail } from "../types";
import type { LedgerEdits } from "./ledgerEdits";
import type { Details } from "./useDetails";
import type { Ledger } from "./useLedger";

export type PositionEdits = ReturnType<typeof usePositionEdits>;

/** A coin is addressed by its symbol and a security by its ISIN. */
function instrumentRef(detail: PositionDetail) {
  return detail.kind === "crypto" ? { symbol: detail.instrument } : { isin: detail.instrument };
}

/** Changes to the open position. They load it again, so its detail shows the result. */
export function usePositionEdits(ledger: Ledger, details: Details, edits: LedgerEdits) {
  const { mutate, notices } = ledger;
  const [pendingTicker, setPendingTicker] = useState(false);
  const [pendingPrice, setPendingPrice] = useState(false);
  const [pendingAlias, setPendingAlias] = useState(false);

  function saveTicker(detail: PositionDetail, symbol: string, exchange: string, currency: string) {
    setPendingTicker(true);
    void mutate(async (client) => {
      await client.setInstrumentTicker({ isin: detail.instrument, symbol, exchange, currency });
      await details.reloadPosition(client);
      notices.setNotice({ kind: "ticker" });
    }).finally(() => setPendingTicker(false));
  }

  function savePrice(detail: PositionDetail, price: string, currency: string, date: string) {
    setPendingPrice(true);
    void mutate(async (client) => {
      await client.setManualPrice({ ...instrumentRef(detail), price, currency, date });
      await details.reloadPosition(client);
      notices.setNotice({ kind: "price" });
    }).finally(() => setPendingPrice(false));
  }

  function clearPrice(detail: PositionDetail) {
    setPendingPrice(true);
    void mutate(async (client) => {
      await client.clearManualPrice(instrumentRef(detail));
      await details.reloadPosition(client);
      notices.setNotice({ kind: "priceCleared" });
    }).finally(() => setPendingPrice(false));
  }

  function saveAlias(detail: PositionDetail, toIsin: string, note: string) {
    setPendingAlias(true);
    void mutate(async (client) => {
      await client.upsertIsinAlias({ fromIsin: detail.instrument, toIsin, note: note || null });
      await details.loadAliases(client);
      await details.moveToSuccessor(client, toIsin);
      notices.setNotice({ kind: "alias" });
    }).finally(() => setPendingAlias(false));
  }

  function deleteAlias(fromIsin: string) {
    setPendingAlias(true);
    void mutate(async (client) => {
      await client.deleteIsinAlias(fromIsin);
      await details.loadAliases(client);
      await details.reloadPosition(client);
      notices.setNotice({ kind: "alias" });
    }).finally(() => setPendingAlias(false));
  }

  /** Delete the coin or the asset behind the position.. */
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
    details.hidePosition();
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
