import { useState } from "react";

import { formatManualRowLabel, manualCategoryBadge } from "../accountDisplay";
import { memberLabel, useI18n } from "../i18n";
import { formatZurichDay } from "../timezone";
import type { FamilyMember, ManualItemInput, ManualRow } from "../types";

const CREATE_CATEGORIES = ["real_estate", "other_asset", "mortgage", "debt"] as const;

export function ManualItemsPanel({
  members,
  manuals,
  pending,
  onUpdateManual,
  onCreateManual,
  onDeleteManual,
}: {
  members: FamilyMember[];
  manuals: ManualRow[];
  pending: boolean;
  onUpdateManual: (id: number, input: ManualItemInput) => void;
  onCreateManual: (input: ManualItemInput) => void;
  onDeleteManual?: (id: number) => void;
}) {
  const { t, locale } = useI18n();
  const [drafts, setDrafts] = useState<Record<number, string>>({});
  const [form, setForm] = useState<ManualItemInput>(emptyManual(members));
  const last = manuals.slice().sort((left, right) => right.updatedAt.localeCompare(left.updatedAt))[0];

  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h2 className="font-serif text-xl tracking-tight">{t("manageHub.manualsTitle")}</h2>
          <p className="mt-1 text-sm text-muted">{t("manageHub.manualsHint")}</p>
        </div>
      </div>
      {manuals.length === 0 ? <p className="mt-4 text-sm text-muted">{t("manage.empty")}</p> : null}
      <ul className="mt-4 divide-y divide-line/70">
        {manuals.map((item) => {
          const draft = drafts[item.id] ?? item.amount;
          return (
            <li key={item.id} className="flex flex-wrap items-center justify-between gap-3 py-3">
              <div className="min-w-0">
                <p className="font-semibold">{formatManualRowLabel(item, members, locale)}</p>
                <p className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted">
                  {item.institution ? <span>{item.institution}</span> : null}
                  <span className="rounded-full bg-sand px-2 py-0.5 text-[10px] font-semibold text-muted">
                    {manualCategoryBadge(item.category, locale)}
                  </span>
                </p>
              </div>
              <div className="flex items-center gap-2">
                <label className="flex items-center gap-1">
                  <span className="sr-only">{t("manage.itemBalance")}</span>
                  <input
                    inputMode="decimal"
                    value={draft}
                    onChange={(event) => setDrafts((current) => ({ ...current, [item.id]: event.target.value }))}
                    className="min-h-11 w-28 rounded-xl border border-line bg-card px-2 py-1 text-sm"
                  />
                  <span className="text-xs text-muted">{t("common.chf")}</span>
                </label>
                <button
                  type="button"
                  disabled={pending}
                  onClick={() =>
                    onUpdateManual(item.id, {
                      name: item.name,
                      category: item.category,
                      amount: draft,
                      currency: item.currency || "CHF",
                      ownerId: item.ownerId,
                      notes: item.notes,
                      institution: item.institution ?? "",
                    })
                  }
                  className="inline-flex min-h-11 items-center justify-center rounded-xl bg-pine-fill px-3 text-sm font-semibold text-white"
                >
                  {t("manage.saveBalance")}
                </button>
                {onDeleteManual ? (
                  <button
                    type="button"
                    disabled={pending}
                    onClick={() => onDeleteManual(item.id)}
                    className="inline-flex min-h-11 items-center justify-center rounded-xl border border-line px-3 text-sm font-semibold text-clay"
                  >
                    {t("manage.deleteItem")}
                  </button>
                ) : null}
              </div>
            </li>
          );
        })}
      </ul>
      {last ? (
        <p className="mt-2 text-xs text-muted">
          {t("manageHub.lastUpdate", {
            name: formatManualRowLabel(last, members, locale),
            when: formatZurichDay(locale, last.updatedAt),
          })}
        </p>
      ) : null}
      <form
        className="mt-5 grid gap-3"
        onSubmit={(event) => {
          event.preventDefault();
          if (!form.name.trim() || !form.amount.trim()) {
            return;
          }
          onCreateManual({ ...form, currency: "CHF" });
          setForm(emptyManual(members));
        }}
      >
        <p className="font-semibold">{t("manage.newItem")}</p>
        <div className="grid gap-3 sm:grid-cols-2">
          <label className="grid gap-1 text-sm">
            <span className="text-muted">{t("manage.itemName")}</span>
            <input
              value={form.name}
              onChange={(event) => setForm({ ...form, name: event.target.value })}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm"
            />
          </label>
          <label className="grid gap-1 text-sm">
            <span className="text-muted">{t("manage.itemCategory")}</span>
            <select
              value={form.category}
              aria-label={t("manage.category")}
              onChange={(event) => setForm({ ...form, category: event.target.value })}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm"
            >
              {manualCategoryOptions(form.category).map((category) => (
                <option key={category} value={category}>
                  {manualCategoryBadge(category, locale)}
                </option>
              ))}
            </select>
          </label>
          <label className="grid gap-1 text-sm">
            <span className="text-muted">{t("manageHub.itemPerson")}</span>
            <select
              value={form.ownerId ?? ""}
              onChange={(event) => setForm({ ...form, ownerId: Number(event.target.value) })}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm"
            >
              {members.map((member) => (
                <option key={member.id} value={member.id}>
                  {memberLabel(locale, member.name)}
                </option>
              ))}
            </select>
          </label>
          <label className="grid gap-1 text-sm">
            <span className="text-muted">{t("manage.itemBalance")}</span>
            <input
              inputMode="decimal"
              value={form.amount}
              onChange={(event) => setForm({ ...form, amount: event.target.value })}
              className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm"
            />
          </label>
        </div>
        <button
          type="submit"
          disabled={pending}
          className="ml-auto min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white"
        >
          {t("manage.saveNewItem")}
        </button>
      </form>
    </section>
  );
}

function emptyManual(members: FamilyMember[]): ManualItemInput {
  return {
    name: "",
    category: "real_estate",
    amount: "",
    currency: "CHF",
    ownerId: members.find((member) => member.kind === "joint")?.id ?? members[0]?.id ?? null,
    notes: "",
    institution: "",
  };
}

function manualCategoryOptions(current: string): string[] {
  if (current === "pillar2") {
    return ["pillar2", ...CREATE_CATEGORIES];
  }
  return [...CREATE_CATEGORIES];
}
