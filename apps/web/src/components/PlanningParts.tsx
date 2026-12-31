import type { ReactNode } from "react";

import { useI18n } from "../i18n";
import { formatAmount } from "../i18n/format";

export const planningField = "mt-1 min-h-11 w-full rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm";

/** Whole francs with the currency in front. */
export function useFrancs(): (value: number) => string {
  const { t, locale } = useI18n();
  return (value) => `${t("common.chf")} ${formatAmount(locale, String(Math.round(value)), 0)}`;
}

/** A row of choices of which one is active. */
export function Choices<T extends string | number>({
  label,
  options,
  value,
  onChange,
}: {
  label: string;
  options: Array<{ value: T; label: string }>;
  value: T;
  onChange: (value: T) => void;
}) {
  return (
    <div role="group" aria-label={label} className="flex max-w-full gap-1 overflow-x-auto rounded-full bg-sand p-1">
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          aria-pressed={option.value === value}
          onClick={() => onChange(option.value)}
          className={`min-h-10 flex-1 whitespace-nowrap rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
            option.value === value ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
          }`}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function EditorField({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <label className="block text-sm">
      <span className="text-muted">{label}</span>
      {children}
      {hint ? <span className="mt-1 block text-xs text-muted">{hint}</span> : null}
    </label>
  );
}

/** Save and cancel, and delete for something that exists. */
export function EditorActions({
  pending,
  onCancel,
  onDelete,
}: {
  pending: boolean;
  onCancel: () => void;
  onDelete?: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="flex flex-wrap justify-end gap-2 pt-1">
      {onDelete ? (
        <button
          type="button"
          disabled={pending}
          onClick={onDelete}
          className="mr-auto min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold text-clay"
        >
          {t("planning.delete")}
        </button>
      ) : null}
      <button
        type="button"
        onClick={onCancel}
        className="min-h-11 rounded-xl border border-line px-3 py-2 text-sm font-semibold"
      >
        {t("planning.cancel")}
      </button>
      <button
        type="submit"
        disabled={pending}
        className="min-h-11 rounded-xl bg-pine-fill px-4 py-2 text-sm font-semibold text-white disabled:opacity-60"
      >
        {t("planning.save")}
      </button>
    </div>
  );
}
