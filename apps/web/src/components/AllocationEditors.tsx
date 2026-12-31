import { useState } from "react";

import { ASSET_CLASSES, CLASS_LABELS, type HeldSecurity } from "../allocation";
import { useI18n } from "../i18n";
import { formatAmount } from "../i18n/format";
import type { AllocationTarget, AssetClass, SecurityProfileInput } from "../types";
import { isAmount, normalizeAmount } from "./hubFormat";
import { EditorActions, planningField } from "./PlanningParts";

/** Percent as typed: empty is `null`, and anything but 0 to `max` is `undefined`. */
function readPercent(raw: string, max: number): string | null | undefined {
  if (raw.trim() === "") {
    return null;
  }
  const value = isAmount(raw) ? normalizeAmount(raw) : "";
  return value !== "" && Number(value) >= 0 && Number(value) <= max ? value : undefined;
}

/** The target share of each asset class. All empty means no target. */
export function TargetsEditor({
  targets,
  pending,
  onSave,
  onCancel,
}: {
  targets: AllocationTarget[];
  pending: boolean;
  onSave: (targets: AllocationTarget[]) => void;
  onCancel: () => void;
}) {
  const { t, locale } = useI18n();
  const [form, setForm] = useState<Partial<Record<AssetClass, string>>>(() =>
    Object.fromEntries(targets.map((target) => [target.assetClass, target.pct])),
  );
  const [invalid, setInvalid] = useState(false);
  const entries = ASSET_CLASSES.map((assetClass) => ({ assetClass, pct: readPercent(form[assetClass] ?? "", 100) }));
  const sum = entries.reduce((total, entry) => total + Number(entry.pct ?? 0), 0);
  const empty = entries.every((entry) => entry.pct === null);

  function submit() {
    if (entries.some((entry) => entry.pct === undefined) || (!empty && Math.abs(sum - 100) > 1e-9)) {
      setInvalid(true);
      return;
    }
    onSave(entries.flatMap(({ assetClass, pct }) => (pct ? [{ assetClass, pct }] : [])));
  }

  return (
    <form
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <p className="text-sm text-muted">{t("analysis.targetsHint")}</p>
      {ASSET_CLASSES.map((assetClass) => (
        <label key={assetClass} className="flex items-center justify-between gap-3 text-sm">
          <span>{t(CLASS_LABELS[assetClass])}</span>
          <span className="flex items-center gap-2 text-muted">
            <input
              inputMode="decimal"
              autoComplete="off"
              value={form[assetClass] ?? ""}
              onChange={(event) => setForm((current) => ({ ...current, [assetClass]: event.target.value }))}
              className="min-h-11 w-20 rounded-xl border border-line bg-card px-3 py-2 text-right text-base text-ink sm:text-sm"
            />
            %
          </span>
        </label>
      ))}
      <p className="flex justify-between border-t border-line/70 pt-3 text-sm font-semibold">
        <span>{t("analysis.total")}</span>
        <span className={empty || Math.abs(sum - 100) < 1e-9 ? "" : "text-clay"}>
          {formatAmount(locale, String(Math.round(sum * 100) / 100), 0)} %
        </span>
      </p>
      {invalid ? (
        <p role="alert" className="text-sm text-clay">
          {t("analysis.targetsInvalid")}
        </p>
      ) : null}
      <EditorActions pending={pending} onCancel={onCancel} />
    </form>
  );
}

/** Asset class and yearly costs of every open security. */
export function ProfilesEditor({
  securities,
  pending,
  onSave,
  onCancel,
}: {
  securities: HeldSecurity[];
  pending: boolean;
  onSave: (changes: Array<{ isin: string; input: SecurityProfileInput }>) => void;
  onCancel: () => void;
}) {
  const { t } = useI18n();
  const [form, setForm] = useState(() =>
    securities.map(({ isin, name, profile }) => ({
      isin,
      name,
      assetClass: profile.assetClass,
      terPct: profile.terPct ?? "",
    })),
  );
  const [invalid, setInvalid] = useState(false);

  function set(isin: string, patch: { assetClass?: AssetClass; terPct?: string }) {
    setForm((current) => current.map((row) => (row.isin === isin ? { ...row, ...patch } : row)));
  }

  function submit() {
    const rows = form.map((row) => ({ ...row, terPct: readPercent(row.terPct, 10) }));
    if (rows.some((row) => row.terPct === undefined)) {
      setInvalid(true);
      return;
    }
    // Saving confirms every class, also a guessed one.
    onSave(rows.map(({ isin, assetClass, terPct }) => ({ isin, input: { assetClass, terPct: terPct ?? null } })));
  }

  return (
    <form
      className="space-y-4"
      onSubmit={(event) => {
        event.preventDefault();
        submit();
      }}
    >
      <p className="text-sm text-muted">{t("analysis.profilesHint")}</p>
      {form.map((row) => (
        <fieldset key={row.isin} className="border-t border-line/70 pt-3 text-sm">
          <legend className="float-left w-full font-semibold">{row.name}</legend>
          <p className="clear-both text-xs text-muted">{row.isin}</p>
          <div className="mt-2 grid grid-cols-[1fr_6rem] gap-3">
            <label className="block">
              <span className="text-muted">{t("analysis.assetClass")}</span>
              <select
                value={row.assetClass}
                onChange={(event) => set(row.isin, { assetClass: event.target.value as AssetClass })}
                className={planningField}
              >
                {ASSET_CLASSES.map((assetClass) => (
                  <option key={assetClass} value={assetClass}>
                    {t(CLASS_LABELS[assetClass])}
                  </option>
                ))}
              </select>
            </label>
            <label className="block">
              <span className="text-muted">{t("analysis.ter")}</span>
              <input
                inputMode="decimal"
                autoComplete="off"
                value={row.terPct}
                onChange={(event) => set(row.isin, { terPct: event.target.value })}
                className={planningField}
              />
            </label>
          </div>
        </fieldset>
      ))}
      {invalid ? (
        <p role="alert" className="text-sm text-clay">
          {t("analysis.terInvalid")}
        </p>
      ) : null}
      <EditorActions pending={pending} onCancel={onCancel} />
    </form>
  );
}
