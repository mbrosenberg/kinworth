import { type ReactNode } from "react";

import { accountPillarBadge, formatAccountDisplayLabel } from "../accountDisplay";
import { memberLabel, useI18n } from "../i18n";
import { formatAmount, formatMoney, formatPercent } from "../i18n/format";
import {
  accountPositions,
  accountTotalValue,
  performanceOf,
  shareOf,
  type AccountPositionRow,
  type PillarAccountRow,
  type PillarId,
} from "../pillars";
import type { Dashboard, DepotHistory, DepotHistoryQuery, FamilyMember } from "../types";
import { DepotHistoryPanel } from "./DepotHistoryPanel";
import { IconButton } from "./HubParts";
import { HubPillar2Years, showsPillar2Years } from "./HubPillar2Years";
import { Money } from "./Money";
import { OverlaySheet } from "./OverlaySheet";
import { PerformanceValue } from "./PerformanceValue";

export function AccountDrawer({
  dashboard,
  row,
  members,
  totalWealth,
  depot = null,
  depotFilters = { range: "1Y", category: "all", accountKey: null },
  depotLoading = false,
  depotRefreshing = false,
  pendingPillar2 = false,
  onDepotFilters,
  onRefreshDepot,
  onSavePillar2Entry,
  onDeletePillar2Entry,
  onClose,
  onBack,
  onOpenPosition,
  onManage,
  children,
}: {
  dashboard: Dashboard;
  row: PillarAccountRow;
  members: FamilyMember[];
  totalWealth: string | null;
  depot?: DepotHistory | null;
  depotFilters?: DepotHistoryQuery;
  depotLoading?: boolean;
  depotRefreshing?: boolean;
  pendingPillar2?: boolean;
  onDepotFilters?: (filters: DepotHistoryQuery) => void;
  onRefreshDepot?: () => void;
  onSavePillar2Entry?: (accountKey: string, year: number, valueChf: string) => void;
  onDeletePillar2Entry?: (accountKey: string, year: number) => void;
  onClose: () => void;
  /** Leaves the nested view passed as `children` and returns to the account. */
  onBack?: () => void;
  onOpenPosition: (position: AccountPositionRow) => void;
  /** Opens the manage drawer, where accounts, cash, coins, and manual items are edited. */
  onManage?: () => void;
  children?: ReactNode;
}) {
  const { t, locale } = useI18n();
  const ownerName =
    row.ownerId === null
      ? t("overview.none")
      : memberLabel(locale, members.find((member) => member.id === row.ownerId)?.name ?? "");
  const title = formatAccountDisplayLabel(
    { key: row.accountKey, name: row.name, institution: row.institution, ownerId: row.ownerId, category: row.category, kind: row.kind },
    members,
    locale,
  );
  const cashScoped = row.bucket === "cash";
  const total = accountTotalValue(row);
  const weight = shareOf(total, totalWealth);
  const performance = cashScoped ? null : performanceOf(row.unrealizedPnl, row.costBasis);
  const positions = accountPositions(dashboard, row);
  const account = dashboard.accounts.find((item) => item.key === row.accountKey && item.kind !== "crypto") ?? null;
  const showDepotChart = row.kind === "broker" && row.bucket === "investments";
  const pillar2Entries = account?.pillar2Entries ?? [];
  // The positions make up the value of a depot. An older yearly value there counts on top, so it can only be deleted.
  const pillar2Depot = account?.kind === "broker";
  const showPillar2 = row.pillar === "pillar2" && (!pillar2Depot || pillar2Entries.length > 0);
  const manualPillar2 =
    row.kind === "manual" && row.manualId !== undefined
      ? (dashboard.manuals ?? []).find((item) => item.id === row.manualId) ?? null
      : null;

  return (
    <OverlaySheet
      onClose={onClose}
      // A position detail is a layer of its own inside this sheet. Escape
      // leaves that layer first and closes the drawer on the next press.
      onEscape={children && onBack ? onBack : onClose}
      closeLabel={t("accountDrawer.close")}
      ariaLabel={title}
      maxWidthClass="sm:max-w-2xl"
    >
        <div className="mb-4 flex justify-end">
          <button
            type="button"
            onClick={onClose}
            aria-label={t("accountDrawer.close")}
            className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-full bg-sand px-3 py-2 text-lg font-semibold text-muted hover:text-ink"
          >
            ×
          </button>
        </div>
        {children ? (
          children
        ) : (
          <>
            <div className="mb-4">
              <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
                {t("accountDrawer.eyebrow", {
                  pillar: pillarLabel(t, row.pillar),
                  bucket: row.bucket === "cash" ? t("pillars.cash") : t("pillars.investments"),
                  owner: ownerName,
                })}
              </p>
              <div className="mt-1 flex flex-wrap items-center gap-2">
                <h2 className="font-serif text-2xl tracking-tight">{title}</h2>
                <span className="rounded-full bg-sand px-2 py-0.5 text-[10px] font-semibold text-muted">
                  {accountPillarBadge({ category: row.category, kind: row.kind }, locale)}
                </span>
              </div>
              <p className="mt-1 text-sm text-muted">{t("accountDrawer.subtitle")}</p>
            </div>
            <div className={`grid gap-3 ${cashScoped ? "" : "sm:grid-cols-2"}`}>
              <article className="rounded-2xl border border-line bg-sand/40 p-4">
                <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
                  {t("accountDrawer.accountTotal")}
                </p>
                <p className="mt-2 font-serif text-2xl tracking-tight">
                  <Money value={total} />
                </p>
                <p className="mt-1 text-sm text-muted">
                  {weight === null
                    ? t("common.notAvailable")
                    : t("accountDrawer.ofWealth", { value: formatPercent(locale, weight) })}
                </p>
              </article>
              {cashScoped ? null : (
                <article className="rounded-2xl border border-line bg-sand/40 p-4">
                  <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">
                    {t("accountDrawer.performance")}
                  </p>
                  <p
                    className={`mt-2 font-serif text-2xl tracking-tight ${
                      performance === null
                        ? "text-muted"
                        : performance.startsWith("-")
                          ? "text-clay"
                          : "text-pine"
                    }`}
                  >
                    {performance === null ? t("accountDrawer.notApplicable") : formatPercent(locale, performance)}
                  </p>
                </article>
              )}
            </div>
            <div className="mt-4 flex flex-wrap gap-2">
              {onManage && cashScoped && row.kind !== "crypto" && row.kind !== "manual" ? (
                <button
                  type="button"
                  onClick={onManage}
                  className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand"
                >
                  {t("accountDrawer.editCash")}
                </button>
              ) : null}
              {onManage && row.kind === "crypto" ? (
                <button
                  type="button"
                  onClick={onManage}
                  className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand"
                >
                  {t("accountDrawer.editCrypto")}
                </button>
              ) : null}
              {onManage && row.kind === "manual" ? (
                <button
                  type="button"
                  onClick={onManage}
                  className="min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold text-ink hover:bg-sand"
                >
                  {t("accountDrawer.editManual")}
                </button>
              ) : null}
            </div>
            {showDepotChart ? (
              <div className="mt-4">
                <DepotHistoryPanel
                  depot={depot}
                  filters={{ ...depotFilters, accountKey: row.accountKey, category: "all" }}
                  baseCurrency={dashboard.headline.baseCurrency}
                  loading={depotLoading}
                  refreshing={depotRefreshing}
                  lockedAccountKey={row.accountKey}
                  compact
                  onFilters={onDepotFilters}
                  onRefresh={onRefreshDepot}
                />
              </div>
            ) : null}
            {showPillar2 ? (
              <div className="mt-4 rounded-2xl border border-line bg-sand/40 p-4">
                {account && onSavePillar2Entry && onDeletePillar2Entry && showsPillar2Years(account) ? (
                  <HubPillar2Years
                    account={account}
                    pending={pendingPillar2}
                    onSave={onSavePillar2Entry}
                    onDelete={onDeletePillar2Entry}
                  />
                ) : (
                  <>
                    <p className="text-sm font-semibold">{t("accountDrawer.pillar2Years")}</p>
                    {pillar2Depot ? (
                      <p className="mt-1 text-sm text-clay">
                        {t("accountDrawer.pillar2DepotHint")}
                        {onDeletePillar2Entry ? ` ${t("accountDrawer.pillar2DepotDelete")}` : null}
                      </p>
                    ) : null}
                    {account && pillar2Entries.length > 0 ? (
                      <ol className="mt-2 space-y-1">
                        {[...pillar2Entries]
                          .sort((left, right) => left.year - right.year)
                          .map((entry) => (
                            <li key={entry.year} className="flex items-center justify-between gap-2 text-sm">
                              <span>{entry.year}</span>
                              <span className="ml-auto">
                                {formatMoney(locale, entry.valueChf)} {dashboard.headline.baseCurrency}
                              </span>
                              {pillar2Depot && onDeletePillar2Entry ? (
                                <IconButton
                                  label={t("hub.pillar2Delete", { year: String(entry.year) })}
                                  danger
                                  onClick={() => onDeletePillar2Entry(account.key, entry.year)}
                                >
                                  ×
                                </IconButton>
                              ) : null}
                            </li>
                          ))}
                      </ol>
                    ) : manualPillar2 ? (
                      <ol className="mt-2 space-y-1">
                        <li className="flex justify-between text-sm">
                          <span>{manualPillar2.updatedAt.slice(0, 4)}</span>
                          <span>
                            {formatMoney(locale, manualPillar2.amount)} {manualPillar2.currency}
                          </span>
                        </li>
                      </ol>
                    ) : (
                      <p className="mt-2 text-sm text-muted">{t("accountDrawer.pillar2Empty")}</p>
                    )}
                  </>
                )}
              </div>
            ) : null}
            <h3 className="mt-6 font-serif text-lg tracking-tight">{t("accountDrawer.positions")}</h3>
            <div className="mt-3 space-y-2 sm:hidden">
              {positions.map((position) => {
                const posWeight = shareOf(position.marketValue, total);
                const posPerf = performanceOf(position.unrealizedPnl, position.costBasis);
                return (
                  <button
                    key={position.id}
                    type="button"
                    onClick={() => onOpenPosition(position)}
                    className="flex min-h-11 w-full items-start justify-between gap-3 rounded-xl border border-line px-3 py-2 text-left hover:bg-sand/50"
                  >
                    <span>
                      <span className="block font-medium">{positionLabel(t, position)}</span>
                      <span className="block text-xs text-muted">{position.ticker ?? position.instrument}</span>
                      <span className="mt-1 block text-xs text-muted">
                        {formatAmount(locale, position.quantity, 0)}
                        {" · "}
                        {position.price === null
                          ? t("common.notAvailable")
                          : `${formatMoney(locale, position.price)} ${position.priceCurrency ?? ""}`}
                      </span>
                    </span>
                    <span className="text-right text-sm">
                      <span className="block">
                        <Money value={position.marketValue} />
                      </span>
                      <span className="block text-xs text-muted">
                        {posWeight === null ? t("common.notAvailable") : formatPercent(locale, posWeight)}
                      </span>
                      <span
                        className={`block text-xs ${
                          posPerf === null ? "text-muted" : posPerf.startsWith("-") ? "text-clay" : "text-pine"
                        }`}
                      >
                        <PerformanceValue
                          kind={position.kind}
                          performance={posPerf}
                          figuresIncomplete={position.figuresIncomplete}
                        />
                      </span>
                    </span>
                  </button>
                );
              })}
              <div className="flex items-center justify-between rounded-xl bg-sand/50 px-3 py-2 text-sm font-semibold">
                <span>{t("accountDrawer.accountTotalFooter")}</span>
                <span>
                  <Money value={total} /> · {formatPercent(locale, "100")}
                </span>
              </div>
            </div>
            <div className="relative mt-3 hidden min-w-0 overflow-x-auto sm:block">
              <table className="w-full border-collapse text-left text-sm">
                <thead className="text-xs uppercase tracking-[0.12em] text-muted">
                  <tr className="border-b border-line">
                    <th className="py-2 pr-2 font-semibold">{t("positions.position")}</th>
                    <th className="py-2 pr-2 text-right font-semibold">{t("accountDrawer.shares")}</th>
                    <th className="py-2 pr-2 text-right font-semibold">{t("accountDrawer.price")}</th>
                    <th className="py-2 pr-2 text-right font-semibold">{t("accountDrawer.value")}</th>
                    <th className="py-2 pr-2 text-right font-semibold">{t("accountDrawer.weight")}</th>
                    <th className="py-2 text-right font-semibold">{t("accountDrawer.perf")}</th>
                  </tr>
                </thead>
                <tbody>
                  {positions.map((position) => {
                    const posWeight = shareOf(position.marketValue, total);
                    const posPerf = performanceOf(position.unrealizedPnl, position.costBasis);
                    return (
                      <tr
                        key={position.id}
                        className="cursor-pointer border-b border-line/70 hover:bg-sand/50"
                        onClick={() => onOpenPosition(position)}
                      >
                        <td className="py-2.5 pr-2">
                          <div className="font-medium">{positionLabel(t, position)}</div>
                          <div className="text-xs text-muted">
                            {position.ticker ?? position.instrument}
                          </div>
                        </td>
                        <td className="py-2.5 pr-2 text-right">{formatAmount(locale, position.quantity, 0)}</td>
                        <td className="py-2.5 pr-2 text-right whitespace-nowrap">
                          {position.price === null ? (
                            t("common.notAvailable")
                          ) : (
                            <>
                              <Money value={position.price} /> {position.priceCurrency}
                            </>
                          )}
                        </td>
                        <td className="py-2.5 pr-2 text-right">
                          <Money value={position.marketValue} />
                        </td>
                        <td className="py-2.5 pr-2 text-right">
                          {posWeight === null ? t("common.notAvailable") : formatPercent(locale, posWeight)}
                        </td>
                        <td
                          className={`py-2.5 text-right ${
                            posPerf === null
                              ? "text-muted"
                              : posPerf.startsWith("-")
                                ? "text-clay"
                                : "text-pine"
                          }`}
                        >
                          <PerformanceValue
                            kind={position.kind}
                            performance={posPerf}
                            figuresIncomplete={position.figuresIncomplete}
                          />
                        </td>
                      </tr>
                    );
                  })}
                  <tr className="bg-sand/50 font-semibold">
                    <td className="py-2.5 pr-2">{t("accountDrawer.accountTotalFooter")}</td>
                    <td className="py-2.5 pr-2" />
                    <td className="py-2.5 pr-2" />
                    <td className="py-2.5 pr-2 text-right">
                      <Money value={total} />
                    </td>
                    <td className="py-2.5 pr-2 text-right">{formatPercent(locale, "100")}</td>
                    <td className="py-2.5" />
                  </tr>
                </tbody>
              </table>
            </div>
          </>
        )}
    </OverlaySheet>
  );
}

function positionLabel(
  t: (key: "accountDrawer.cashChf" | "accountDrawer.cashForeign") => string,
  position: AccountPositionRow,
): string {
  if (position.kind !== "cash") {
    return position.name;
  }
  return position.instrument === "CHF" ? t("accountDrawer.cashChf") : t("accountDrawer.cashForeign");
}

function pillarLabel(
  t: (key: "pillars.freeTitle" | "pillars.pillar3aTitle" | "pillars.pillar2Title") => string,
  id: PillarId,
): string {
  if (id === "pillar3a") {
    return t("pillars.pillar3aTitle");
  }
  if (id === "pillar2") {
    return t("pillars.pillar2Title");
  }
  return t("pillars.freeTitle");
}
