import { useState } from "react";

import { memberLabel, useI18n } from "../i18n";
import type { AccountSnapshot, FamilyMember, SavingGoal, SavingGoalInput } from "../types";
import { isAmount, isPositiveAmount } from "./hubFormat";
import { EditorActions, EditorField, planningField } from "./PlanningParts";

/** The form for one saving goal. Without a goal it creates one. */
export function GoalEditor({
  goal,
  accounts,
  members,
  ownerId,
  pending,
  onSave,
  onDelete,
  onCancel,
}: {
  goal: SavingGoal | null;
  /** Accounts that no other goal uses. */
  accounts: AccountSnapshot[];
  members: FamilyMember[];
  /** Owner of a new goal. */
  ownerId: number | null;
  pending: boolean;
  onSave: (input: SavingGoalInput) => void;
  onDelete: () => void;
  onCancel: () => void;
}) {
  const { t, locale } = useI18n();
  const joint = members.find((member) => member.kind === "joint");
  const [form, setForm] = useState({
    name: goal?.name ?? "",
    targetChf: goal?.targetChf ?? "",
    monthlyChf: goal?.monthlyChf ?? "",
    dueMonth: goal?.dueMonth ?? "",
    accountKey: goal?.accountKey ?? "",
    savedChf: goal?.savedChf ?? "0",
    ownerId: goal?.ownerId ?? ownerId ?? joint?.id ?? members[0]?.id ?? 0,
  });
  const [invalid, setInvalid] = useState(false);

  function set(patch: Partial<typeof form>) {
    setForm((current) => ({ ...current, ...patch }));
  }

  function submit() {
    const optional = (value: string) => value.trim() === "" || (isAmount(value) && !value.trim().startsWith("-"));
    const dueMonth = form.dueMonth.trim();
    if (
      form.name.trim() === "" ||
      !isPositiveAmount(form.targetChf) ||
      !optional(form.monthlyChf) ||
      !optional(form.savedChf) ||
      (dueMonth !== "" && !/^\d{4}-(0[1-9]|1[0-2])$/.test(dueMonth))
    ) {
      setInvalid(true);
      return;
    }
    setInvalid(false);
    onSave({
      ...form,
      name: form.name.trim(),
      monthlyChf: form.monthlyChf.trim() || "0",
      savedChf: form.savedChf.trim() || "0",
      dueMonth: dueMonth || null,
      accountKey: form.accountKey || null,
    });
  }

  return (
    <form
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <EditorField label={t("planning.goalName")}>
        <input
          value={form.name}
          maxLength={64}
          autoComplete="off"
          onChange={(event) => set({ name: event.target.value })}
          className={planningField}
        />
      </EditorField>
      <div className="grid grid-cols-2 gap-3">
        <EditorField label={t("planning.goalTarget")}>
          <input
            inputMode="decimal"
            autoComplete="off"
            value={form.targetChf}
            onChange={(event) => set({ targetChf: event.target.value })}
            className={planningField}
          />
        </EditorField>
        <EditorField label={t("planning.goalMonthly")}>
          <input
            inputMode="decimal"
            autoComplete="off"
            value={form.monthlyChf}
            onChange={(event) => set({ monthlyChf: event.target.value })}
            className={planningField}
          />
        </EditorField>
      </div>
      <EditorField label={t("planning.goalDue")} hint={t("planning.goalDueHint")}>
        <input
          type="month"
          placeholder="2030-12"
          value={form.dueMonth}
          onChange={(event) => set({ dueMonth: event.target.value })}
          className={planningField}
        />
      </EditorField>
      <EditorField label={t("planning.goalAccount")} hint={t("planning.goalAccountHint")}>
        <select
          value={form.accountKey}
          onChange={(event) => set({ accountKey: event.target.value })}
          className={planningField}
        >
          <option value="">{t("planning.goalNoAccount")}</option>
          {accounts.map((account) => (
            <option key={account.key} value={account.key}>
              {account.name}
            </option>
          ))}
        </select>
      </EditorField>
      {form.accountKey === "" ? (
        <EditorField label={t("planning.goalSaved")}>
          <input
            inputMode="decimal"
            autoComplete="off"
            value={form.savedChf}
            onChange={(event) => set({ savedChf: event.target.value })}
            className={planningField}
          />
        </EditorField>
      ) : null}
      <EditorField label={t("planning.goalOwner")}>
        <select
          value={form.ownerId}
          onChange={(event) => set({ ownerId: Number(event.target.value) })}
          className={planningField}
        >
          {members.map((member) => (
            <option key={member.id} value={member.id}>
              {memberLabel(locale, member.name)}
            </option>
          ))}
        </select>
      </EditorField>
      {invalid ? (
        <p role="alert" className="text-sm text-clay">
          {t("planning.goalInvalid")}
        </p>
      ) : null}
      <EditorActions pending={pending} onCancel={onCancel} onDelete={goal ? onDelete : undefined} />
    </form>
  );
}
