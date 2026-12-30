import { useMemo, useState } from "react";

import { memberLabel, useI18n } from "../i18n";
import { formatMoney } from "../i18n/format";
import { monthlyRows, planMonthlyUpdate, type SaveMonthlyUpdate } from "../monthlyUpdate";
import type { AccountSnapshot, FamilyMember } from "../types";

export function MonthlyUpdateCard({
  accounts,
  members,
  monthLabel,
  yearLabel,
  pending,
  monthlyOpen = true,
  onSave,
}: {
  accounts: AccountSnapshot[];
  members: FamilyMember[];
  monthLabel: string;
  yearLabel: string;
  pending: boolean;
  monthlyOpen?: boolean;
  onSave: SaveMonthlyUpdate;
}) {
  const { t, locale } = useI18n();
  const rows = useMemo(() => monthlyRows(accounts), [accounts]);
  const [drafts, setDrafts] = useState<Record<string, string>>({});

  async function save() {
    if (await onSave(planMonthlyUpdate(rows, drafts, Number(yearLabel)))) {
      setDrafts({});
    }
  }

  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h2 className="font-serif text-xl tracking-tight">
            {t("wealthHome.monthlyCard", { month: monthLabel, year: yearLabel })}
          </h2>
          <p className="mt-1 text-sm text-muted">{t("wealthHome.monthlyHint")}</p>
        </div>
        <span className="rounded-full bg-gold-soft px-3 py-1 text-xs font-semibold text-gold">
          {monthlyOpen
            ? t("wealthHome.monthlyOpenCount", { count: String(rows.length) })
            : t("quickEntry.monthlyDone")}
        </span>
      </div>
      <ul className="mt-4 space-y-3">
        {rows.map(({ id, account, currency, stored }) => {
          const owner = members.find((member) => member.id === account.ownerId);
          return (
            <li key={id} className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <p className="font-semibold">
                  {account.name}
                  {owner ? ` · ${memberLabel(locale, owner.name)}` : ""}
                </p>
                <p className="text-xs text-muted">
                  {t("wealthHome.lastStand", {
                    currency,
                    value: formatMoney(locale, stored),
                    month: monthLabel,
                  })}
                </p>
              </div>
              <label className="flex items-center gap-2">
                <input
                  inputMode="decimal"
                  value={drafts[id] ?? stored}
                  onChange={(event) => setDrafts((current) => ({ ...current, [id]: event.target.value }))}
                  className="min-h-11 w-36 rounded-xl border border-line bg-card px-3 py-2 text-right text-base sm:text-sm"
                  aria-label={`${account.name} ${currency}`}
                />
                <span className="text-sm text-muted">{currency}</span>
              </label>
            </li>
          );
        })}
      </ul>
      <p className="mt-4 text-sm text-muted">{t("wealthHome.autoValued")}</p>
      <div className="mt-4 flex justify-end">
        <button
          type="button"
          disabled={pending}
          onClick={() => {
            void save();
          }}
          className="min-h-11 rounded-xl bg-pine-fill px-4 py-2 text-sm font-semibold text-white disabled:opacity-60"
        >
          {t("wealthHome.save")}
        </button>
      </div>
    </section>
  );
}
