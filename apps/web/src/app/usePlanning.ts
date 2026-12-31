import { useEffect, useState } from "react";

import type { Dashboard, PensionPlanInput, PlanningView, SavingGoal, SavingGoalInput } from "../types";
import { goalToInput } from "../undo";
import type { Ledger } from "./useLedger";

export type Planning = ReturnType<typeof usePlanning>;
export type PlanningEdits = Omit<Planning, "view">;

/** Saving goals and pension details. They are loaded only while the planning page is `shown`. */
export function usePlanning(ledger: Ledger, dashboard: Dashboard | null, shown: boolean) {
  const { clientRef, notices, mutate, undo } = ledger;
  const [view, setView] = useState<PlanningView | null>(null);
  const [pending, setPending] = useState(false);

  // An undo and every other change load a new dashboard, and the goals show balances of it.
  useEffect(() => {
    const client = clientRef.current;
    if (!client || dashboard === null || !shown) {
      return;
    }
    let cancelled = false;
    void client
      .loadPlanning()
      .then((next) => {
        if (!cancelled) {
          setView(next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          notices.showFailure(err);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [dashboard, shown]);

  async function reload() {
    const client = clientRef.current;
    if (client) {
      setView(await client.loadPlanning());
    }
  }

  function change(action: Parameters<typeof mutate>[0]) {
    setPending(true);
    return mutate(action, reload).finally(() => setPending(false));
  }

  /** Create a goal, or replace `previous`. Resolves to false when it failed. */
  async function saveGoal(previous: SavingGoal | null, input: SavingGoalInput) {
    const ok = await change((client) =>
      previous ? client.updateSavingGoal(previous.id, input) : client.createSavingGoal(input),
    );
    if (ok && previous) {
      undo.offer({ kind: "saved", action: { type: "goalUpdate", id: previous.id, previous: goalToInput(previous) } });
    }
    return ok;
  }

  async function deleteGoal(goal: SavingGoal) {
    const ok = await change((client) => client.deleteSavingGoal(goal.id));
    if (ok) {
      undo.offer({ kind: "deleted", action: { type: "goalDelete", previous: goalToInput(goal) } });
    }
    return ok;
  }

  function savePension(memberId: number, input: PensionPlanInput) {
    return change((client) => client.savePensionPlan(memberId, input));
  }

  return { view, pending, saveGoal, deleteGoal, savePension };
}
