import { useMemo, useState } from "react";

import { accountPillarBadge, formatAccountDisplayLabel } from "../accountDisplay";
import { memberLabel, useI18n } from "../i18n";
import { formatAmount, formatMoney, formatPercent } from "../i18n/format";
import { pillar3aMaximum } from "../lib/pillar3a";
import {
  accountPositions,
  groupPillars,
  shareOf,
  wealthTotals,
  type PillarAccountRow,
  type WealthBucketId,
} from "../pillars";
import { filterableMembers } from "../personFilter";
import type { Dashboard, FamilyMember } from "../types";
import { Money } from "./Money";

export function PillarDrilldown({
  dashboard,
  bucket,
  members,
  onBack,
  onOpenAccount,
  onOpenPositions,
  onImport,
}: {
  dashboard: Dashboard;
  bucket: WealthBucketId;
  members: FamilyMember[];
  onBack: () => void;
  onOpenAccount: (row: PillarAccountRow) => void;
  onOpenPositions: (accountKey?: string) => void;
  onImport?: (accountKey: string) => void;
}) {
  const { t, locale } = useI18n();
  const totals = wealthTotals(dashboard);
  const groups = groupPillars(dashboard);
  const rows = rowsForBucket(bucket, groups);
  const value = valueForBucket(bucket, dashboard);
  const share = shareOf(value, totals.totalWealth);
  const people = filterableMembers(members);
  const [openId, setOpenId] = useState<string | null>(rows[0]?.id ?? null);
  const title =
    bucket === "freeInvestments"
      ? t("wealthHome.freeTitle")
      : bucket === "pillar3a"
        ? t("wealthHome.pillar3aTitle")
        : bucket === "pillar2"
          ? t("wealthHome.pillar2Title")
          : bucket === "reserves"
            ? t("wealthHome.reservesTitle")
            : t("wealthHome.propertyTitle");

  const personTotals = useMemo(() => {
    return people.map((person) => {
      const owned = rows.filter((row) => row.ownerId === person.id);
      const sum = owned.reduce((acc, row) => acc + Number(row.value ?? 0), 0);
      return { person, value: String(sum) };
    });
  }, [people, rows]);

  const year = new Date().getFullYear();

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <button type="button" onClick={onBack} className="w-fit text-sm font-semibold text-muted hover:text-ink">
        ← {t("wealthHome.back")}
      </button>
      <section className="rounded-[22px] border border-line bg-card p-4 sm:p-6">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div>
            <p className="text-xs font-semibold uppercase tracking-[0.16em] text-muted">
              {bucket === "pillar3a" ? t("wealthHome.pillar3aAll") : title}
            </p>
            <p className="mt-2 font-serif text-4xl tracking-tight">
              <Money value={value} whole withCurrency />
            </p>
            <p className="mt-2 text-sm text-muted">
              {share === null || value === null
                ? t("common.notAvailable")
                : t("wealthHome.ofNetWorth", {
                    share: formatPercent(locale, share).replace("%", ""),
                    value: formatMoney(locale, value),
                  })}
            </p>
          </div>
          {bucket === "pillar3a" ? (
            <span className="rounded-full bg-pine-soft px-3 py-1 text-xs font-semibold text-pine">
              {t("wealthHome.pillar3aSubtitle")}
            </span>
          ) : null}
        </div>
        {personTotals.length > 0 && bucket !== "property" ? (
          <div className="mt-5 grid gap-3 md:grid-cols-2">
            {personTotals.map(({ person, value: personValue }) => {
              const personShare = shareOf(personValue, value);
              return (
                <div key={person.id} className="rounded-2xl bg-sand/40 p-3">
                  <div className="flex items-baseline justify-between gap-3">
                    <p className="font-semibold">{memberLabel(locale, person.name)}</p>
                    <p className="font-semibold">
                      <Money value={personValue} withCurrency />
                    </p>
                  </div>
                  <div className="mt-2 h-2 overflow-hidden rounded-full bg-sand">
                    <span
                      className="block h-full bg-pine-fill"
                      style={{ width: `${personShare === null ? 0 : Math.max(0, Number(personShare))}%` }}
                    />
                  </div>
                  <p className="mt-1 text-xs text-muted">
                    {personShare === null
                      ? t("common.notAvailable")
                      : bucket === "pillar3a"
                        ? t("wealthHome.personShare", { value: formatPercent(locale, personShare).replace("%", "") })
                        : t("wealthHome.personShareOf", { value: formatPercent(locale, personShare).replace("%", "") })}
                  </p>
                </div>
              );
            })}
          </div>
        ) : null}
        {bucket === "pillar3a" ? (
          <p className="mt-5 text-sm text-muted">
            {t("wealthHome.pillar3aMaximum", {
              year: String(year),
              amount: formatAmount(locale, String(pillar3aMaximum(year)), 0),
            })}
          </p>
        ) : null}
      </section>
      {bucket === "property" ? (
        <PropertyList dashboard={dashboard} />
      ) : (
        <section className="rounded-[22px] border border-line bg-card p-4 sm:p-5">
          <div className="mb-3 flex items-center justify-between">
            <h2 className="font-serif text-xl tracking-tight">{t("wealthHome.accounts")}</h2>
            <p className="text-sm text-muted">
              {rows.length === 1
                ? t("wealthHome.accountCountOne")
                : t("wealthHome.accountCount", { count: String(rows.length) })}
            </p>
          </div>
          <ul className="divide-y divide-line/70">
            {rows.map((row) => {
              const open = openId === row.id;
              const positions = accountPositions(dashboard, row);
              return (
                <li key={row.id}>
                  <button
                    type="button"
                    aria-expanded={open}
                    onClick={() => setOpenId(open ? null : row.id)}
                    className="flex min-h-16 w-full items-center gap-3 py-3 text-left"
                  >
                    <span className="min-w-0 flex-1">
                      <span className="flex flex-wrap items-center gap-2">
                        <span className="font-semibold">{formatAccountDisplayLabel(row, members, locale)}</span>
                        <span className="rounded-full bg-sand px-2 py-0.5 text-[10px] font-semibold text-muted">
                          {accountPillarBadge({ category: row.category, kind: row.kind }, locale)}
                        </span>
                      </span>
                      <span className="block text-sm text-muted">
                        {row.bucket === "cash" ? t("pillars.cash") : t("pillars.investments")} · {positions.length}
                      </span>
                    </span>
                    <span className="font-semibold">
                      <Money value={row.value} withCurrency />
                    </span>
                    <span aria-hidden="true">{open ? "▾" : "›"}</span>
                  </button>
                  {open ? (
                    <div className="mb-3 rounded-2xl bg-sand/40 p-3">
                      <ul className="space-y-2 text-sm">
                        {positions.map((position) => (
                          <li key={position.id} className="flex items-center justify-between gap-3">
                            <span>{position.name}</span>
                            <span>
                              <Money value={position.marketValue} withCurrency />
                            </span>
                          </li>
                        ))}
                      </ul>
                      <div className="mt-3 flex flex-wrap gap-2">
                        <button
                          type="button"
                          onClick={() => onOpenAccount(row)}
                          className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
                        >
                          {t("wealthHome.openPositions")}
                        </button>
                        {row.kind === "broker" && onImport ? (
                          <button
                            type="button"
                            onClick={() => onImport(row.accountKey)}
                            className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
                          >
                            {t("wealthHome.importCsv")}
                          </button>
                        ) : null}
                        <button
                          type="button"
                          onClick={() => onOpenPositions(row.accountKey)}
                          className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
                        >
                          {t("positions.title")}
                        </button>
                      </div>
                    </div>
                  ) : null}
                </li>
              );
            })}
          </ul>
        </section>
      )}
    </div>
  );
}

function rowsForBucket(
  bucket: WealthBucketId,
  groups: ReturnType<typeof groupPillars>,
): PillarAccountRow[] {
  if (bucket === "freeInvestments") {
    return groups.find((group) => group.id === "free")?.investments ?? [];
  }
  if (bucket === "reserves") {
    return groups.find((group) => group.id === "free")?.cash ?? [];
  }
  if (bucket === "pillar3a") {
    const group = groups.find((item) => item.id === "pillar3a");
    return [...(group?.cash ?? []), ...(group?.investments ?? [])];
  }
  if (bucket === "pillar2") {
    const group = groups.find((item) => item.id === "pillar2");
    return [...(group?.cash ?? []), ...(group?.investments ?? [])];
  }
  return [];
}

function valueForBucket(bucket: WealthBucketId, dashboard: Dashboard): string | null {
  const totals = wealthTotals(dashboard);
  const groups = groupPillars(dashboard);
  if (bucket === "freeInvestments") {
    return groups.find((group) => group.id === "free")?.investedTotal ?? null;
  }
  if (bucket === "reserves") {
    return groups.find((group) => group.id === "free")?.cashTotal ?? null;
  }
  if (bucket === "pillar3a") {
    return totals.pillar3a;
  }
  if (bucket === "pillar2") {
    return totals.pillar2;
  }
  return totals.realEstateNet;
}

function PropertyList({ dashboard }: { dashboard: Dashboard }) {
  const { t } = useI18n();
  const items = (dashboard.manuals ?? []).filter(
    (item) =>
      item.category === "real_estate" ||
      item.category === "other_asset" ||
      item.category === "mortgage" ||
      item.category === "debt" ||
      item.isLiability,
  );
  return (
    <section className="rounded-[22px] border border-line bg-card p-4 sm:p-5">
      <h2 className="font-serif text-xl tracking-tight">{t("wealthHome.propertyTitle")}</h2>
      {items.length === 0 ? (
        <p className="mt-3 text-sm text-muted">{t("wealthHome.propertyEmpty")}</p>
      ) : (
        <ul className="mt-3 divide-y divide-line/70">
          {items.map((item) => (
            <li key={item.id} className="flex items-center justify-between gap-3 py-3">
              <span>{item.name}</span>
              <span>
                <Money value={item.signedBase} withCurrency />
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
