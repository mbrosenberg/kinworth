import { useState } from "react";

import { useI18n } from "../i18n";
import { formatAmount } from "../i18n/format";
import { ahvMaximum } from "../lib/pension";
import { FIRST_GAP_YEAR, pillar3aMaximum } from "../lib/pillar3a";
import type { PensionPlan, PensionPlanInput } from "../types";
import { isAmount } from "./hubFormat";
import { EditorActions, EditorField, planningField } from "./PlanningParts";

/** What one person reads in the AHV forecast, the pension certificate, and the 3a statements. */
export function PensionEditor({
  plan,
  year,
  pending,
  onSave,
  onCancel,
}: {
  plan: PensionPlan;
  /** Current calendar year. */
  year: number;
  pending: boolean;
  onSave: (input: PensionPlanInput) => void;
  onCancel: () => void;
}) {
  const { t, locale } = useI18n();
  const [birthYear, setBirthYear] = useState(plan.birthYear === null ? "" : String(plan.birthYear));
  const [ahv, setAhv] = useState(plan.ahvMonthlyChf ?? "");
  const [fund, setFund] = useState(plan.fundMonthlyChf ?? "");
  const [buyIn, setBuyIn] = useState(plan.buyInChf ?? "");
  const [paid, setPaid] = useState<Record<number, string>>(() =>
    Object.fromEntries(plan.pillar3aPayments.map((payment) => [payment.year, payment.amountChf])),
  );
  const [invalid, setInvalid] = useState(false);
  const years = [...new Set([...yearsFrom(FIRST_GAP_YEAR, year), ...plan.pillar3aPayments.map((payment) => payment.year)])].sort(
    (left, right) => left - right,
  );
  const francs = (value: number) => formatAmount(locale, String(value), 0);

  function submit() {
    const payments = years
      .map((of) => ({ year: of, amountChf: (paid[of] ?? "").trim() }))
      .filter((payment) => payment.amountChf !== "");
    const amounts = [ahv, fund, buyIn].filter((value) => value.trim() !== "");
    const valid = [...amounts, ...payments.map((payment) => payment.amountChf)].every(
      (value) => isAmount(value) && !value.trim().startsWith("-"),
    );
    const born = birthYear.trim();
    if (!valid || (born !== "" && !(/^\d{4}$/.test(born) && Number(born) >= 1900 && Number(born) <= year))) {
      setInvalid(true);
      return;
    }
    setInvalid(false);
    onSave({
      birthYear: born === "" ? null : Number(born),
      ahvMonthlyChf: ahv.trim() || null,
      fundMonthlyChf: fund.trim() || null,
      buyInChf: buyIn.trim() || null,
      pillar3aPayments: payments,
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
      <p className="text-sm text-muted">{t("planning.pensionIntro")}</p>
      <EditorField label={t("planning.birthYear")}>
        <input
          inputMode="numeric"
          autoComplete="off"
          maxLength={4}
          value={birthYear}
          onChange={(event) => setBirthYear(event.target.value)}
          className={planningField}
        />
      </EditorField>
      <EditorField label={t("planning.ahvMonthly")} hint={t("planning.ahvMonthlyHint")}>
        <input
          inputMode="decimal"
          autoComplete="off"
          value={ahv}
          onChange={(event) => setAhv(event.target.value)}
          className={planningField}
        />
      </EditorField>
      <button
        type="button"
        onClick={() => setAhv(String(ahvMaximum(year)))}
        className="min-h-8 rounded-full border border-line bg-sand/60 px-3 py-1 text-xs font-semibold text-ink"
      >
        {t("planning.ahvMaximum", { amount: francs(ahvMaximum(year)) })}
      </button>
      <EditorField label={t("planning.fundMonthly")} hint={t("planning.fundMonthlyHint")}>
        <input
          inputMode="decimal"
          autoComplete="off"
          value={fund}
          onChange={(event) => setFund(event.target.value)}
          className={planningField}
        />
      </EditorField>
      <EditorField label={t("planning.buyIn")} hint={t("planning.buyInHint")}>
        <input
          inputMode="decimal"
          autoComplete="off"
          value={buyIn}
          onChange={(event) => setBuyIn(event.target.value)}
          className={planningField}
        />
      </EditorField>
      <fieldset>
        <legend className="text-sm text-muted">{t("planning.paid3a")}</legend>
        <div className="mt-1 grid grid-cols-2 gap-3">
          {years.map((of) => (
            <label key={of} className="block text-xs text-muted">
              {t("planning.paid3aYear", { year: String(of), maximum: francs(pillar3aMaximum(of)) })}
              <input
                inputMode="decimal"
                autoComplete="off"
                value={paid[of] ?? ""}
                onChange={(event) => setPaid((current) => ({ ...current, [of]: event.target.value }))}
                className={`${planningField} text-ink`}
              />
            </label>
          ))}
        </div>
        <p className="mt-1 text-xs text-muted">{t("planning.paid3aHint")}</p>
      </fieldset>
      {invalid ? (
        <p role="alert" className="text-sm text-clay">
          {t("planning.pensionInvalid")}
        </p>
      ) : null}
      <EditorActions pending={pending} onCancel={onCancel} />
    </form>
  );
}

function yearsFrom(first: number, last: number): number[] {
  return Array.from({ length: Math.max(0, last - first + 1) }, (_, index) => first + index);
}
