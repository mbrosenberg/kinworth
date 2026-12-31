import type { ReactNode } from "react";

import { formatManualRowLabel, manualCategoryBadge } from "../accountDisplay";
import { memberLabel, useI18n, type MessageKey } from "../i18n";
import { formatDate } from "../i18n/format";
import { formatMoney } from "../i18n/format";
import { formatZurichClock, formatZurichDay } from "../timezone";
import type { AccountSnapshot, FamilyMember, IsinAliasView, ManualRow } from "../types";
import { LanguageToggle } from "./LanguageToggle";
import { ThemeToggle } from "./ThemeToggle";

export function ManageHub({
  members,
  accounts,
  manuals,
  aliases,
  unpricedCount,
  lastMarketRefreshAt,
  lastImportAt = null,
  preview,
  onClose,
  onOpenAccounts,
  onImport,
  onOpenManuals,
  onOpenQuotes,
  onOpenMembers,
  onRefresh,
  onLockVault,
  onChangePassword,
}: {
  members: FamilyMember[];
  accounts: AccountSnapshot[];
  manuals: ManualRow[];
  aliases: IsinAliasView[];
  unpricedCount: number;
  lastMarketRefreshAt: string | null;
  lastImportAt?: string | null;
  preview: boolean;
  onClose: () => void;
  onOpenAccounts: () => void;
  onImport: () => void;
  onOpenManuals: () => void;
  onOpenQuotes: () => void;
  onOpenMembers: () => void;
  onRefresh: () => void;
  onLockVault?: () => void;
  onChangePassword?: () => void;
}) {
  const { t, locale } = useI18n();
  const people = members.filter((member) => member.kind !== "joint");
  const pillar2 = manuals.filter((item) => item.category === "pillar2");
  const property = manuals.filter((item) => item.category !== "pillar2");

  return (
    <div className="flex min-w-0 flex-col gap-4">
      <div className="flex items-start justify-between gap-3">
        <div>
          <h1 className="font-serif text-3xl tracking-tight">{t("manageHub.title")}</h1>
          <p className="mt-1 text-sm text-muted">{t("manageHub.subtitle")}</p>
        </div>
        <button
          type="button"
          onClick={onClose}
          className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
        >
          {t("manageHub.close")}
        </button>
      </div>
      <div className="grid gap-3 md:grid-cols-2">
        <HubCard title={t("manageHub.accounts")} hint={t("manageHub.accountsHint")} action={t("manageHub.open")} onClick={onOpenAccounts}>
          {people.map((person) => (
            <Row
              key={person.id}
              label={memberLabel(locale, person.name)}
              value={accountCountLabel(t, accounts.filter((account) => account.ownerId === person.id).length)}
            />
          ))}
          <Row
            label={t("manage.joint")}
            value={accountCountLabel(
              t,
              accounts.filter((account) => {
                const owner = members.find((member) => member.id === account.ownerId);
                return owner?.kind === "joint";
              }).length,
            )}
          />
        </HubCard>
        <HubCard title={t("manageHub.import")} hint={t("manageHub.importHint")} action={t("manageHub.importAction")} onClick={onImport}>
          <Row
            label={t("manageHub.lastImport")}
            value={lastImportAt ? formatDate(locale, lastImportAt.slice(0, 10)) : t("manageHub.never")}
          />
          <Row label={t("manageHub.formats")} value={t("manageHub.formatsValue")} />
        </HubCard>
        <HubCard title={t("manageHub.manuals")} hint={t("manageHub.manualsHint")} action={t("manageHub.open")} onClick={onOpenManuals}>
          {pillar2.slice(0, 3).map((item) => (
            <Row
              key={item.id}
              label={`${formatManualRowLabel(item, members, locale)} · ${manualCategoryBadge(item.category, locale)}`}
              value={`${t("common.chf")} ${formatMoney(locale, item.amountBase ?? item.amount)}`}
            />
          ))}
          <Row
            label={t("wealthHome.propertyTitle")}
            value={property.length === 0 ? t("manageHub.none") : String(property.length)}
          />
        </HubCard>
        <HubCard title={t("manageHub.quotes")} hint={t("manageHub.quotesHint")} action={t("manageHub.open")} onClick={onOpenQuotes}>
          <Row label={t("manageHub.unmapped")} value={t("manageHub.unmappedCount", { count: String(unpricedCount) })} />
          <Row
            label={t("manageHub.quotesStatus")}
            value={
              lastMarketRefreshAt
                ? t("manageHub.quotesUpdated", {
                    day: formatZurichDay(locale, lastMarketRefreshAt),
                    time: formatZurichClock(lastMarketRefreshAt),
                  })
                : t("manageHub.never")
            }
          />
          <Row label={t("manageHub.mapped")} value={String(aliases.length)} />
          <button
            type="button"
            onClick={(event) => {
              event.stopPropagation();
              onRefresh();
            }}
            className="mt-3 min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
          >
            {t("manageHub.refresh")}
          </button>
        </HubCard>
        <HubCard title={t("manageHub.members")} hint={t("manageHub.membersHint")} action={t("manageHub.open")} onClick={onOpenMembers}>
          <Row
            label={t("manageHub.people")}
            value={members.map((member) => memberLabel(locale, member.name)).join(" · ")}
          />
        </HubCard>
        <HubCard title={t("manageHub.vault")} hint={t("manageHub.vaultHint")} action={t("manageHub.open")} onClick={onChangePassword ?? onLockVault ?? (() => undefined)}>
          <Row label={t("manageHub.vaultState")} value={t("manageHub.unlocked")} />
          <div className="mt-3 flex items-center justify-between gap-3">
            <p className="text-sm text-muted">{t("manageHub.appearance")}</p>
            <ThemeToggle />
          </div>
          <div className="mt-3 flex items-center justify-between gap-3">
            <p className="text-sm text-muted">{t("language.label")}</p>
            <LanguageToggle />
          </div>
          {onChangePassword ? (
            <button
              type="button"
              onClick={(event) => {
                event.stopPropagation();
                onChangePassword();
              }}
              className="mt-3 min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
            >
              {t("header.changePassword")}
            </button>
          ) : null}
          {onLockVault ? (
            <button
              type="button"
              onClick={(event) => {
                event.stopPropagation();
                onLockVault();
              }}
              className="mt-3 min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
            >
              {t("header.lockVault")}
            </button>
          ) : null}
        </HubCard>
      </div>
      <p className="rounded-[22px] border border-line bg-card px-4 py-3 text-sm text-muted">
        {t("manageHub.footer")}
        {preview ? ` · ${t("manageHub.demo")}` : ""}
      </p>
    </div>
  );
}

function HubCard({
  title,
  hint,
  action,
  onClick,
  children,
}: {
  title: string;
  hint: string;
  action: string;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <section className="rounded-[22px] border border-line bg-card p-4">
      <button type="button" onClick={onClick} className="flex w-full items-start justify-between gap-3 text-left">
        <span>
          <span className="block font-serif text-xl tracking-tight">{title}</span>
          <span className="mt-1 block text-sm text-muted">{hint}</span>
        </span>
        <span className="shrink-0 text-sm font-semibold text-muted">{action}</span>
      </button>
      <div className="mt-3 space-y-2">{children}</div>
    </section>
  );
}

function accountCountLabel(
  t: (key: MessageKey, vars?: Record<string, string>) => string,
  count: number,
): string {
  return count === 1 ? t("wealthHome.accountCountOne") : t("wealthHome.accountCount", { count: String(count) });
}

function Row({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-baseline justify-between gap-3 text-sm">
      <span className="text-muted">{label}</span>
      <span className="text-right font-medium">{value}</span>
    </div>
  );
}
