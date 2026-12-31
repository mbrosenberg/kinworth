import { useState } from "react";

import { CATEGORY_COLORS, categoryLabel } from "../cashflowCategories";
import { memberLabel, useI18n } from "../i18n";
import type {
  CashflowCategory,
  FamilyMember,
  MemberIncomeInput,
  MemberIncomeView,
  RecurringExpenseInput,
  RecurringExpenseView,
  RecurringSavingInput,
  RecurringSavingView,
  RecurringTaxInput,
  RecurringTaxView,
} from "../types";
import { isPositiveAmount, normalizeAmount } from "./hubFormat";

export type CashflowEntryKind = "income" | "expense" | "saving" | "tax";

type CreateCategoryHandler = {
  (kind: "expense" | "saving" | "tax", name: string, color: string): Promise<CashflowCategory | null>;
};

const fieldClass =
  "mt-1 min-h-11 w-full rounded-xl border border-line px-3 py-2 text-base sm:text-sm";

export function CashflowEntryEditor({
  members,
  kind,
  expense,
  saving,
  tax,
  incomes,
  expenseCategories,
  savingCategories,
  taxCategories,
  pending,
  onKindChange,
  onSaveExpense,
  onSaveSaving,
  onSaveTax,
  onSaveIncome,
  onCreateCategory,
  onDeleteExpense,
  onDeleteSaving,
  onDeleteTax,
  onCancel,
  initialIncomeMemberId,
}: {
  members: FamilyMember[];
  kind: CashflowEntryKind;
  expense: RecurringExpenseView | null;
  saving?: RecurringSavingView | null;
  tax?: RecurringTaxView | null;
  incomes: MemberIncomeView[];
  expenseCategories: CashflowCategory[];
  savingCategories: CashflowCategory[];
  taxCategories?: CashflowCategory[];
  pending: boolean;
  onKindChange: (kind: CashflowEntryKind) => void;
  onSaveExpense: (input: RecurringExpenseInput) => void;
  onSaveSaving?: (input: RecurringSavingInput) => void;
  onSaveTax?: (input: RecurringTaxInput) => void;
  onSaveIncome: (memberId: number, input: MemberIncomeInput) => void;
  onCreateCategory?: CreateCategoryHandler;
  onDeleteExpense?: () => void;
  onDeleteSaving?: () => void;
  onDeleteTax?: () => void;
  onCancel: () => void;
  initialIncomeMemberId?: number;
}) {
  const { t, locale } = useI18n();
  const people = members.filter((member) => member.kind === "person");
  const defaultPerson = people[0]?.id ?? null;
  const allocation = kind === "tax" ? tax : saving;
  const allocationCategories = kind === "tax" ? (taxCategories ?? []) : savingCategories;
  const [expenseForm, setExpenseForm] = useState<RecurringExpenseInput>({
    name: expense?.name ?? "",
    category: expense?.category ?? expenseCategories[0]?.slug ?? "housing",
    amount: expense?.amount ?? "",
    currency: expense?.currency ?? "CHF",
    frequency: expense?.frequency ?? "monthly",
    ownerId: expense?.ownerId ?? defaultPerson,
    notes: expense?.notes ?? "",
  });
  const [savingForm, setSavingForm] = useState<RecurringSavingInput>({
    name: allocation?.name ?? "",
    category: allocation?.category ?? allocationCategories[0]?.slug ?? (kind === "tax" ? "taxes" : "etf_investments"),
    amount: allocation?.amount ?? "",
    currency: allocation?.currency ?? "CHF",
    frequency: allocation?.frequency ?? "monthly",
    ownerId: allocation?.ownerId ?? defaultPerson,
    notes: allocation?.notes ?? "",
    splits: allocation?.splits.map((split) => ({ memberId: split.memberId, amount: split.amount })) ?? [],
  });
  const [splitEnabled, setSplitEnabled] = useState((allocation?.splits.length ?? 0) > 0);
  const [incomeMemberId, setIncomeMemberId] = useState(initialIncomeMemberId ?? people[0]?.id ?? 0);
  const storedIncome = incomes.find((income) => income.memberId === incomeMemberId);
  const [salaryGross, setSalaryGross] = useState(storedIncome?.monthlyGross ?? "");
  const [salaryNet, setSalaryNet] = useState(storedIncome?.monthlyNet ?? "");
  const [allowance, setAllowance] = useState(storedIncome?.monthlyAllowance ?? "0");
  const [salaryMonths, setSalaryMonths] = useState(storedIncome?.salaryMonths ?? 12);
  const [bonusGross, setBonusGross] = useState(storedIncome?.annualBonusGross ?? "0");
  const [bonusNet, setBonusNet] = useState(storedIncome?.annualBonusNet ?? "0");
  const [newCategoryName, setNewCategoryName] = useState("");
  const [creatingCategory, setCreatingCategory] = useState(false);
  const [invalid, setInvalid] = useState(false);

  function selectIncomePerson(memberId: number) {
    const stored = incomes.find((income) => income.memberId === memberId);
    setIncomeMemberId(memberId);
    setSalaryGross(stored?.monthlyGross ?? "");
    setSalaryNet(stored?.monthlyNet ?? "");
    setAllowance(stored?.monthlyAllowance ?? "0");
    setSalaryMonths(stored?.salaryMonths ?? 12);
    setBonusGross(stored?.annualBonusGross ?? "0");
    setBonusNet(stored?.annualBonusNet ?? "0");
  }

  async function createInlineCategory(categoryKind: "expense" | "saving" | "tax") {
    if (!onCreateCategory || !newCategoryName.trim()) {
      return;
    }
    const created = await onCreateCategory(
      categoryKind,
      newCategoryName.trim(),
      CATEGORY_COLORS[0] ?? "#64748b",
    );
    if (!created) {
      return;
    }
    if (categoryKind === "expense") {
      setExpenseForm({ ...expenseForm, category: created.slug });
    } else {
      setSavingForm({ ...savingForm, category: created.slug });
    }
    setNewCategoryName("");
    setCreatingCategory(false);
  }

  function submit() {
    if (kind === "expense") {
      if (!expenseForm.name.trim() || !isPositiveAmount(expenseForm.amount)) {
        setInvalid(true);
        return;
      }
      setInvalid(false);
      onSaveExpense({
        ...expenseForm,
        notes: expenseForm.notes?.trim() ? expenseForm.notes : null,
      });
      return;
    }
    if (kind === "saving" || kind === "tax") {
      if (!savingForm.name.trim() || !isPositiveAmount(savingForm.amount)) {
        setInvalid(true);
        return;
      }
      // People with an empty or zero amount take no part in the split.
      const splits = splitEnabled
        ? (savingForm.splits ?? []).filter((split) => Number(normalizeAmount(split.amount)) !== 0)
        : [];
      if (splitEnabled) {
        const splitTotal = splits.reduce((sum, split) => sum + Number(normalizeAmount(split.amount)), 0);
        if (
          splits.length === 0 ||
          !splits.every((split) => isPositiveAmount(split.amount)) ||
          Math.abs(splitTotal - Number(normalizeAmount(savingForm.amount))) > 0.001
        ) {
          setInvalid(true);
          return;
        }
      }
      setInvalid(false);
      const payload = {
        ...savingForm,
        notes: savingForm.notes?.trim() ? savingForm.notes : null,
        splits,
      };
      if (kind === "tax") {
        onSaveTax?.(payload);
      } else {
        onSaveSaving?.(payload);
      }
      return;
    }
    if (!incomeMemberId || !isPositiveAmount(salaryNet) || !isPositiveAmount(salaryGross)) {
      setInvalid(true);
      return;
    }
    setInvalid(false);
    onSaveIncome(incomeMemberId, {
      monthlyGross: salaryGross,
      monthlyNet: salaryNet,
      monthlyAllowance: allowance || "0",
      salaryMonths,
      annualBonusGross: bonusGross || "0",
      annualBonusNet: bonusNet || "0",
      currency: storedIncome?.currency ?? "CHF",
    });
  }

  return (
    <form
      className="space-y-3 pb-4 sm:space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <div role="group" aria-label={t("cashflowEntry.income")} className="flex rounded-full bg-sand p-1">
        <KindButton pressed={kind === "income"} label={t("cashflowEntry.income")} onClick={() => onKindChange("income")} />
        <KindButton pressed={kind === "expense"} label={t("cashflowEntry.expense")} onClick={() => onKindChange("expense")} />
        <KindButton pressed={kind === "tax"} label={t("cashflowEntry.taxType")} onClick={() => onKindChange("tax")} />
        <KindButton pressed={kind === "saving"} label={t("cashflowEntry.savingType")} onClick={() => onKindChange("saving")} />
      </div>
      {kind === "expense" ? (
        <>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.name")}</span>
            <input
              value={expenseForm.name}
              autoComplete="off"
              onChange={(event) => setExpenseForm({ ...expenseForm, name: event.target.value })}
              className={fieldClass}
            />
          </label>
          <div className="grid grid-cols-2 gap-2 sm:gap-3">
            <label className="block text-sm">
              <span className="text-muted">{t("cashflowEntry.amount", { currency: expenseForm.currency })}</span>
              <input
                inputMode="decimal"
                autoComplete="off"
                value={expenseForm.amount}
                onChange={(event) => setExpenseForm({ ...expenseForm, amount: event.target.value })}
                className={fieldClass}
              />
            </label>
            <label className="block text-sm">
              <span className="text-muted">{t("cashflowEntry.frequency")}</span>
              <select
                value={expenseForm.frequency}
                onChange={(event) => setExpenseForm({ ...expenseForm, frequency: event.target.value })}
                className={fieldClass}
              >
                <option value="monthly">{t("cashflow.monthly")}</option>
                <option value="quarterly">{t("cashflow.quarterly")}</option>
                <option value="yearly">{t("cashflow.yearly")}</option>
              </select>
            </label>
          </div>
          <CategorySelect
            label={t("cashflowEntry.category")}
            value={expenseForm.category}
            categories={expenseCategories}
            creating={creatingCategory}
            newName={newCategoryName}
            onChange={(category) => {
              if (category === "__new__") {
                setCreatingCategory(true);
                return;
              }
              setExpenseForm({ ...expenseForm, category });
            }}
            onNewName={setNewCategoryName}
            onCreate={() => void createInlineCategory("expense")}
          />
          <PersonField
            people={people}
            joint={members.find((member) => member.kind === "joint" && member.id === expenseForm.ownerId) ?? null}
            value={expenseForm.ownerId ?? defaultPerson}
            onChange={(ownerId) => setExpenseForm({ ...expenseForm, ownerId })}
          />
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.notes")}</span>
            <input
              value={expenseForm.notes ?? ""}
              autoComplete="off"
              onChange={(event) => setExpenseForm({ ...expenseForm, notes: event.target.value })}
              className={fieldClass}
            />
          </label>
        </>
      ) : null}
      {kind === "saving" || kind === "tax" ? (
        <>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.name")}</span>
            <input
              value={savingForm.name}
              autoComplete="off"
              onChange={(event) => setSavingForm({ ...savingForm, name: event.target.value })}
              className={fieldClass}
            />
          </label>
          <CategorySelect
            label={t("cashflowEntry.category")}
            value={savingForm.category}
            categories={allocationCategories}
            creating={creatingCategory}
            newName={newCategoryName}
            onChange={(category) => {
              if (category === "__new__") {
                setCreatingCategory(true);
                return;
              }
              setSavingForm({ ...savingForm, category });
            }}
            onNewName={setNewCategoryName}
            onCreate={() => void createInlineCategory(kind === "tax" ? "tax" : "saving")}
          />
          <div className="grid grid-cols-2 gap-2 sm:gap-3">
            <label className="block text-sm">
              <span className="text-muted">{t("cashflowEntry.amount", { currency: savingForm.currency })}</span>
              <input
                inputMode="decimal"
                autoComplete="off"
                value={savingForm.amount}
                onChange={(event) => setSavingForm({ ...savingForm, amount: event.target.value })}
                className={fieldClass}
              />
            </label>
            <label className="block text-sm">
              <span className="text-muted">{t("cashflowEntry.frequency")}</span>
              <select
                value={savingForm.frequency}
                onChange={(event) => setSavingForm({ ...savingForm, frequency: event.target.value })}
                className={fieldClass}
              >
                <option value="monthly">{t("cashflow.monthly")}</option>
                <option value="quarterly">{t("cashflow.quarterly")}</option>
                <option value="yearly">{t("cashflow.yearly")}</option>
              </select>
            </label>
          </div>
          <label className="flex items-center gap-2 text-sm">
            <input
              type="checkbox"
              checked={splitEnabled}
              onChange={(event) => {
                const enabled = event.target.checked;
                setSplitEnabled(enabled);
                if (enabled && (savingForm.splits ?? []).length === 0) {
                  setSavingForm({
                    ...savingForm,
                    splits: people.map((person) => ({ memberId: person.id, amount: "" })),
                  });
                }
              }}
            />
            {t("cashflowEntry.splitToggle")}
          </label>
          {splitEnabled ? (
            <div className="space-y-2">
              {people.map((person) => {
                const current = savingForm.splits?.find((split) => split.memberId === person.id)?.amount ?? "";
                return (
                  <label key={person.id} className="block text-sm">
                    <span className="text-muted">
                      {memberLabel(locale, person.name)} · {t("cashflowEntry.splitAmount")}
                    </span>
                    <input
                      inputMode="decimal"
                      value={current}
                      onChange={(event) => {
                        const splits = people.map((item) => ({
                          memberId: item.id,
                          amount:
                            item.id === person.id
                              ? event.target.value
                              : (savingForm.splits?.find((split) => split.memberId === item.id)?.amount ?? ""),
                        }));
                        setSavingForm({ ...savingForm, splits });
                      }}
                      className={fieldClass}
                    />
                  </label>
                );
              })}
            </div>
          ) : (
            <PersonField
              people={people}
              joint={null}
              value={savingForm.ownerId ?? defaultPerson}
              onChange={(ownerId) => setSavingForm({ ...savingForm, ownerId })}
            />
          )}
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.notes")}</span>
            <input
              value={savingForm.notes ?? ""}
              autoComplete="off"
              onChange={(event) => setSavingForm({ ...savingForm, notes: event.target.value })}
              className={fieldClass}
            />
          </label>
        </>
      ) : null}
      {kind === "income" ? (
        <>
          <fieldset>
            <legend className="text-sm text-muted">{t("cashflowEntry.person")}</legend>
            <div className="mt-2 flex flex-wrap gap-2">
              {people.map((member) => (
                <PersonChip
                  key={member.id}
                  pressed={incomeMemberId === member.id}
                  label={memberLabel(locale, member.name)}
                  onClick={() => selectIncomePerson(member.id)}
                />
              ))}
            </div>
          </fieldset>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.salaryGross")}</span>
            <input
              inputMode="decimal"
              autoComplete="off"
              value={salaryGross}
              onChange={(event) => setSalaryGross(event.target.value)}
              className={fieldClass}
            />
          </label>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.salaryNet")}</span>
            <input
              inputMode="decimal"
              autoComplete="off"
              value={salaryNet}
              onChange={(event) => setSalaryNet(event.target.value)}
              className={fieldClass}
            />
          </label>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.allowance")}</span>
            <input
              inputMode="decimal"
              autoComplete="off"
              value={allowance}
              onChange={(event) => setAllowance(event.target.value)}
              className={fieldClass}
            />
          </label>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.salaryMonths")}</span>
            <select
              value={salaryMonths}
              onChange={(event) => setSalaryMonths(Number(event.target.value))}
              className={fieldClass}
            >
              <option value={12}>12</option>
              <option value={13}>13</option>
            </select>
            <span className="mt-1 block text-xs text-muted">{t("cashflowEntry.salaryMonthsHint")}</span>
          </label>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.bonusGross")}</span>
            <input
              inputMode="decimal"
              autoComplete="off"
              value={bonusGross}
              onChange={(event) => setBonusGross(event.target.value)}
              className={fieldClass}
            />
          </label>
          <label className="block text-sm">
            <span className="text-muted">{t("cashflowEntry.bonusNet")}</span>
            <input
              inputMode="decimal"
              autoComplete="off"
              value={bonusNet}
              onChange={(event) => setBonusNet(event.target.value)}
              className={fieldClass}
            />
          </label>
        </>
      ) : null}
      {invalid ? (
        <p className="text-sm text-clay">
          {kind === "expense"
            ? t("cashflowEntry.invalidExpense")
            : kind === "saving"
              ? t("cashflowEntry.invalidSaving")
              : kind === "tax"
                ? t("cashflowEntry.invalidTax")
                : t("cashflowEntry.invalidIncome")}
        </p>
      ) : null}
      <div className="flex flex-wrap justify-end gap-2 pt-1">
        <button
          type="button"
          onClick={onCancel}
          className="min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold"
        >
          {t("cashflowEntry.cancel")}
        </button>
        {kind === "expense" && expense && onDeleteExpense ? (
          <button
            type="button"
            onClick={onDeleteExpense}
            className="min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold text-clay"
          >
            {t("expenseEditor.delete")}
          </button>
        ) : null}
        {kind === "saving" && saving && onDeleteSaving ? (
          <button
            type="button"
            onClick={onDeleteSaving}
            className="min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold text-clay"
          >
            {t("cashflow.delete")}
          </button>
        ) : null}
        {kind === "tax" && tax && onDeleteTax ? (
          <button
            type="button"
            onClick={onDeleteTax}
            className="min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold text-clay"
          >
            {t("cashflow.delete")}
          </button>
        ) : null}
        <button
          type="submit"
          disabled={pending}
          className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90 disabled:opacity-60"
        >
          {pending ? t("cashflowEntry.saving") : t("cashflowEntry.save")}
        </button>
      </div>
    </form>
  );
}

function CategorySelect({
  label,
  value,
  categories,
  creating,
  newName,
  onChange,
  onNewName,
  onCreate,
}: {
  label: string;
  value: string;
  categories: CashflowCategory[];
  creating: boolean;
  newName: string;
  onChange: (value: string) => void;
  onNewName: (value: string) => void;
  onCreate: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="space-y-2">
      <label className="block text-sm">
        <span className="text-muted">{label}</span>
        <select value={creating ? "__new__" : value} onChange={(event) => onChange(event.target.value)} className={fieldClass}>
          {categories.map((category) => (
            <option key={category.slug} value={category.slug}>
              {categoryLabel(t, category.slug, categories)}
            </option>
          ))}
          <option value="__new__">{t("cashflowCategories.newCategory")}</option>
        </select>
      </label>
      {creating ? (
        <div className="flex gap-2">
          <input
            value={newName}
            aria-label={t("cashflowCategories.name")}
            onChange={(event) => onNewName(event.target.value)}
            className={fieldClass}
          />
          <button type="button" onClick={onCreate} className="mt-1 min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold">
            {t("cashflowCategories.add")}
          </button>
        </div>
      ) : null}
    </div>
  );
}

function PersonField({
  people,
  joint,
  value,
  onChange,
}: {
  people: FamilyMember[];
  joint: FamilyMember | null;
  value: number | null;
  onChange: (id: number) => void;
}) {
  const { t, locale } = useI18n();
  return (
    <fieldset>
      <legend className="text-sm text-muted">{t("cashflowEntry.person")}</legend>
      <div className="mt-2 flex flex-wrap gap-2">
        {people.map((member) => (
          <PersonChip
            key={member.id}
            pressed={value === member.id}
            label={memberLabel(locale, member.name)}
            onClick={() => onChange(member.id)}
          />
        ))}
        {joint ? (
          <PersonChip pressed={value === joint.id} label={memberLabel(locale, joint.name)} onClick={() => onChange(joint.id)} />
        ) : null}
      </div>
    </fieldset>
  );
}

function KindButton({ pressed, label, onClick }: { pressed: boolean; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={`min-h-10 flex-1 rounded-full px-3 py-1 text-xs font-semibold ${
        pressed ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
      }`}
    >
      {label}
    </button>
  );
}

function PersonChip({ pressed, label, onClick }: { pressed: boolean; label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={`min-h-10 rounded-full px-3 py-1 text-xs font-semibold ${
        pressed ? "bg-pine-fill text-white" : "bg-sand text-muted hover:text-ink"
      }`}
    >
      {label}
    </button>
  );
}
