import { useState } from "react";

import { CATEGORY_COLORS, categoryLabel, displayCategoryColor } from "../cashflowCategories";
import { useI18n } from "../i18n";
import type { CashflowCategory, CashflowCategoryKind } from "../types";

const fieldClass =
  "mt-1 min-h-11 w-full rounded-xl border border-line px-3 py-2 text-base sm:text-sm";

export function CashflowCategoryManager({
  expenseCategories,
  savingCategories,
  taxCategories,
  pending,
  initialKind = "expense",
  onCreate,
  onUpdate,
  onDelete,
}: {
  expenseCategories: CashflowCategory[];
  savingCategories: CashflowCategory[];
  taxCategories: CashflowCategory[];
  pending: boolean;
  initialKind?: CashflowCategoryKind;
  onCreate: (kind: CashflowCategoryKind, name: string, color: string) => void;
  onUpdate: (slug: string, name: string, color: string) => void;
  onDelete: (slug: string, reassignTo: string) => void;
}) {
  const { t } = useI18n();
  const [kind, setKind] = useState<CashflowCategoryKind>(initialKind);
  const [name, setName] = useState("");
  const [color, setColor] = useState(CATEGORY_COLORS[0] ?? "#64748b");
  const [editing, setEditing] = useState<string | null>(null);
  const [editName, setEditName] = useState("");
  const [reassign, setReassign] = useState<Record<string, string>>({});
  const categories = kind === "saving" ? savingCategories : kind === "tax" ? taxCategories : expenseCategories;
  const fallback = kind === "saving" ? "other_saving" : kind === "tax" ? "taxes" : "other";

  return (
    <div className="space-y-4 pb-4">
      <div role="group" aria-label={t("cashflowCategories.title")} className="flex rounded-full bg-sand p-1">
        <button
          type="button"
          aria-pressed={kind === "expense"}
          onClick={() => setKind("expense")}
          className={`min-h-10 flex-1 rounded-full px-3 py-1 text-xs font-semibold ${
            kind === "expense" ? "bg-card text-ink shadow-sm" : "text-muted"
          }`}
        >
          {t("cashflowCategories.expenses")}
        </button>
        <button
          type="button"
          aria-pressed={kind === "tax"}
          onClick={() => setKind("tax")}
          className={`min-h-10 flex-1 rounded-full px-3 py-1 text-xs font-semibold ${
            kind === "tax" ? "bg-card text-ink shadow-sm" : "text-muted"
          }`}
        >
          {t("cashflowCategories.taxes")}
        </button>
        <button
          type="button"
          aria-pressed={kind === "saving"}
          onClick={() => setKind("saving")}
          className={`min-h-10 flex-1 rounded-full px-3 py-1 text-xs font-semibold ${
            kind === "saving" ? "bg-card text-ink shadow-sm" : "text-muted"
          }`}
        >
          {t("cashflowCategories.savings")}
        </button>
      </div>
      <p className="text-sm text-muted">{t("cashflowCategories.customOnly")}</p>
      <ul className="space-y-2">
        {categories.map((category) => (
          <li key={category.slug} className="rounded-2xl border border-line px-3 py-3">
            <div className="flex items-center justify-between gap-3">
              <span className="flex items-center gap-2 text-sm">
                <span
                  className="inline-block h-2.5 w-2.5 rounded-full"
                  style={{ backgroundColor: displayCategoryColor(category.color) }}
                />
                {categoryLabel(t, category.slug, categories)}
              </span>
              {category.isDefault ? null : (
                <div className="flex gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      setEditing(category.slug);
                      setEditName(category.name);
                    }}
                    className="text-sm font-semibold text-pine"
                  >
                    {t("cashflowCategories.rename")}
                  </button>
                  <button
                    type="button"
                    disabled={pending}
                    onClick={() => onDelete(category.slug, reassign[category.slug] ?? fallback)}
                    className="text-sm font-semibold text-clay"
                  >
                    {t("cashflowCategories.delete")}
                  </button>
                </div>
              )}
            </div>
            {category.isDefault ? null : (
              <label className="mt-2 block text-sm">
                <span className="text-muted">{t("cashflowCategories.reassign")}</span>
                <select
                  value={reassign[category.slug] ?? fallback}
                  onChange={(event) => setReassign({ ...reassign, [category.slug]: event.target.value })}
                  className={fieldClass}
                >
                  {categories
                    .filter((item) => item.slug !== category.slug)
                    .map((item) => (
                      <option key={item.slug} value={item.slug}>
                        {categoryLabel(t, item.slug, categories)}
                      </option>
                    ))}
                </select>
              </label>
            )}
            {editing === category.slug ? (
              <div className="mt-2 flex gap-2">
                <input value={editName} onChange={(event) => setEditName(event.target.value)} className={fieldClass} />
                <button
                  type="button"
                  disabled={pending}
                  onClick={() => {
                    onUpdate(category.slug, editName, category.color);
                    setEditing(null);
                  }}
                  className="mt-1 min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold"
                >
                  {t("cashflowCategories.save")}
                </button>
              </div>
            ) : null}
          </li>
        ))}
      </ul>
      <label className="block text-sm">
        <span className="text-muted">{t("cashflowCategories.name")}</span>
        <input value={name} onChange={(event) => setName(event.target.value)} className={fieldClass} />
      </label>
      <fieldset>
        <legend className="text-sm text-muted">{t("cashflowCategories.color")}</legend>
        <div className="mt-2 flex flex-wrap gap-2">
          {CATEGORY_COLORS.map((item) => (
            <button
              key={item}
              type="button"
              aria-pressed={color === item}
              onClick={() => setColor(item)}
              className={`h-8 w-8 rounded-full border ${color === item ? "border-ink" : "border-line"}`}
              style={{ backgroundColor: item }}
            />
          ))}
        </div>
      </fieldset>
      <button
        type="button"
        disabled={pending || !name.trim()}
        onClick={() => {
          onCreate(kind, name.trim(), color);
          setName("");
        }}
        className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
      >
        {t("cashflowCategories.add")}
      </button>
    </div>
  );
}
