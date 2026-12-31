import { useState, type ComponentProps } from "react";

import { Drawer } from "../components/Drawer";
import { GoalEditor } from "../components/GoalEditor";
import { GoalsBoard } from "../components/GoalsBoard";
import { PensionEditor } from "../components/PensionEditor";
import { Choices } from "../components/PlanningParts";
import { ProjectionBoard } from "../components/ProjectionBoard";
import { memberLabel, useI18n } from "../i18n";
import { todayLocalIso } from "../timezone";
import type { PensionPlan, SavingGoal } from "../types";
import type { Planning } from "./usePlanning";

type Tab = "goals" | "compound";

/** The planning page: goals and pension, and the compound interest calculator. */
export function PlanningPage({
  planning,
  canEdit,
  ...board
}: ComponentProps<typeof ProjectionBoard> & { planning: Planning; canEdit: boolean }) {
  const { t, locale } = useI18n();
  const [tab, setTab] = useState<Tab>("goals");
  /** The goal in the drawer, `null` for a new one, or `undefined` while the drawer is closed. */
  const [goal, setGoal] = useState<SavingGoal | null>();
  const [plan, setPlan] = useState<PensionPlan | null>(null);
  const { dashboard, personFilter = null } = board;
  const { view } = planning;
  const usedAccounts = new Set(
    (view?.goals ?? []).filter((item) => item.id !== goal?.id).map((item) => item.accountKey),
  );
  const planName = dashboard.familyMembers.find((member) => member.id === plan?.memberId)?.name ?? "";

  async function closeAfter(saved: Promise<boolean>, close: () => void) {
    if (await saved) {
      close();
    }
  }

  return (
    <>
      <div className="self-start">
        <Choices<Tab>
          label={t("planning.tabs")}
          options={[
            { value: "goals", label: t("planning.tabGoals") },
            { value: "compound", label: t("planning.tabCompound") },
          ]}
          value={tab}
          onChange={setTab}
        />
      </div>
      {tab === "compound" ? (
        <ProjectionBoard key={personFilter ?? "all"} {...board} />
      ) : view ? (
        <GoalsBoard
          key={personFilter ?? "all"}
          dashboard={dashboard}
          cashflow={board.cashflow}
          planning={view}
          personFilter={personFilter}
          {...(canEdit && {
            onAddGoal: () => setGoal(null),
            onEditGoal: setGoal,
            onEditPension: setPlan,
          })}
        />
      ) : null}
      <Drawer
        title={t(goal ? "planning.editGoalTitle" : "planning.addGoalTitle")}
        open={goal !== undefined}
        onClose={() => setGoal(undefined)}
      >
        {goal !== undefined ? (
          <GoalEditor
            key={goal?.id ?? "new"}
            goal={goal}
            accounts={dashboard.accounts.filter((account) => !usedAccounts.has(account.key))}
            members={dashboard.familyMembers}
            ownerId={personFilter}
            pending={planning.pending}
            onSave={(input) => void closeAfter(planning.saveGoal(goal, input), () => setGoal(undefined))}
            onDelete={() => goal && void closeAfter(planning.deleteGoal(goal), () => setGoal(undefined))}
            onCancel={() => setGoal(undefined)}
          />
        ) : null}
      </Drawer>
      <Drawer
        title={t("planning.pensionFor", { name: memberLabel(locale, planName) })}
        open={plan !== null}
        onClose={() => setPlan(null)}
      >
        {plan ? (
          <PensionEditor
            key={plan.memberId}
            plan={plan}
            year={Number(todayLocalIso().slice(0, 4))}
            pending={planning.pending}
            onSave={(input) => void closeAfter(planning.savePension(plan.memberId, input), () => setPlan(null))}
            onCancel={() => setPlan(null)}
          />
        ) : null}
      </Drawer>
    </>
  );
}
