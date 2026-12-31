import { useEffect, useRef, useState } from "react";

import type {
  AllocationTarget,
  AnalysisRange,
  Dashboard,
  InvestmentAnalysis,
  SecurityProfileInput,
} from "../types";
import type { Ledger } from "./useLedger";

export type Analysis = ReturnType<typeof useAnalysis>;

/** Returns and targets of the depots. They are loaded only while the analysis page is `shown`. */
export function useAnalysis(ledger: Ledger, dashboard: Dashboard | null, person: number | null, shown: boolean) {
  const { clientRef, notices, mutate } = ledger;
  const [range, setRange] = useState<AnalysisRange>("YTD");
  const [view, setView] = useState<InvestmentAnalysis | null>(null);
  const [pending, setPending] = useState(false);
  /** Only the answer to the latest request is shown. */
  const requests = useRef(0);

  async function load() {
    const client = clientRef.current;
    if (!client) {
      return;
    }
    const request = ++requests.current;
    const next = await client.loadAnalysis(range, person);
    if (request === requests.current) {
      setView(next);
    }
  }

  useEffect(() => {
    if (dashboard === null || !shown) {
      return;
    }
    const request = requests.current + 1;
    load().catch((err: unknown) => {
      if (request === requests.current) {
        notices.showFailure(err);
      }
    });
    return () => {
      requests.current += 1;
    };
  }, [dashboard, person, range, shown]);

  function change(action: Parameters<typeof mutate>[0]) {
    setPending(true);
    return mutate(action, load).finally(() => setPending(false));
  }

  return {
    /** The figures of another person or period are never shown under the wrong name. */
    view: view && view.ownerId === person ? view : null,
    range,
    setRange,
    pending,
    saveTargets: (targets: AllocationTarget[]) =>
      change(async (client) => {
        await client.saveAllocationTargets(targets);
      }),
    saveProfiles: (changes: Array<{ isin: string; input: SecurityProfileInput }>) =>
      change(async (client) => {
        for (const { isin, input } of changes) {
          await client.saveSecurityProfile(isin, input);
        }
      }),
    /** Fetch the daily closes, which include the index. */
    loadPrices: () =>
      change(async (client) => {
        await client.refreshDepotHistory({ range: "1M", category: "all", accountKey: null, ownerId: person });
      }),
  };
}
