import { memberLabel, useI18n } from "../i18n";
import { filterableMembers } from "../personFilter";
import type { SessionUser } from "../runtime";
import type { FamilyMember } from "../types";
import { GearMenu } from "./GearMenu";
import { Logo } from "./Logo";

export type DashboardView = "wealth" | "cashflow" | "mortgage" | "planning" | "settings";

export function Header({
  view,
  members,
  personFilter,
  pendingRefresh,
  lastMarketRefreshAt = null,
  cachedQuoteCount = 0,
  fallbackQuoteCount = 0,
  onView,
  onPersonFilter,
  onRefresh,
  onManage,
  onExport,
  onSettings,
  onLogout,
  onLockVault,
  user = null,
}: {
  view: DashboardView;
  members: FamilyMember[];
  personFilter: number | null;
  pendingRefresh: boolean;
  lastMarketRefreshAt?: string | null;
  cachedQuoteCount?: number;
  fallbackQuoteCount?: number;
  onView: (view: DashboardView) => void;
  onPersonFilter: (ownerId: number | null) => void;
  onRefresh?: () => void;
  onManage?: () => void;
  onExport?: () => void;
  onSettings?: () => void;
  onLogout?: () => void;
  onLockVault?: () => void;
  user?: SessionUser | null;
}) {
  const { t } = useI18n();
  const ordered = filterableMembers(members);
  const quotesLive = Boolean(lastMarketRefreshAt) && cachedQuoteCount === 0 && fallbackQuoteCount === 0;

  return (
    <header className="pt-[env(safe-area-inset-top)]">
      <div className="flex items-center justify-between gap-3">
        <p className="flex shrink-0 items-center gap-2 font-serif text-xl tracking-tight text-ink sm:text-2xl">
          <Logo />
          {t("app.title")}
        </p>
        <div
          role="group"
          aria-label={t("view.label")}
          className="hidden rounded-full bg-sand p-1 md:flex"
        >
          <ViewButton pressed={view === "wealth"} label={t("view.wealth")} onClick={() => onView("wealth")} />
          <ViewButton pressed={view === "cashflow"} label={t("view.cashflow")} onClick={() => onView("cashflow")} />
          <ViewButton pressed={view === "mortgage"} label={t("view.mortgage")} onClick={() => onView("mortgage")} />
          <ViewButton pressed={view === "planning"} label={t("view.planning")} onClick={() => onView("planning")} />
          {user?.role === "admin" ? (
            <ViewButton pressed={view === "settings"} label={t("view.settings")} onClick={() => onView("settings")} />
          ) : null}
        </div>
        <div className="flex items-center gap-2">
          {view !== "settings" ? (
            <PersonPills
              members={ordered}
              personFilter={personFilter}
              onPersonFilter={onPersonFilter}
              className="hidden md:flex"
            />
          ) : null}
          <GearMenu
            lastMarketRefreshAt={lastMarketRefreshAt}
            pendingRefresh={pendingRefresh}
            quotesLive={quotesLive}
            onRefresh={onRefresh}
            onManage={onManage}
            onExport={onExport}
            onSettings={onSettings}
            onLockVault={onLockVault}
            onLogout={onLogout}
            user={user}
          />
        </div>
      </div>
      {view !== "settings" ? (
        <PersonPills
          members={ordered}
          personFilter={personFilter}
          onPersonFilter={onPersonFilter}
          className="mt-3 flex md:hidden"
        />
      ) : null}
    </header>
  );
}

function PersonPills({
  members,
  personFilter,
  onPersonFilter,
  className,
}: {
  members: FamilyMember[];
  personFilter: number | null;
  onPersonFilter: (ownerId: number | null) => void;
  className: string;
}) {
  const { t, locale } = useI18n();
  return (
    <div
      role="group"
      aria-label={t("personFilter.label")}
      className={`max-w-full gap-1 overflow-x-auto rounded-full bg-sand p-1 ${className}`}
    >
      <button
        type="button"
        aria-pressed={personFilter === null}
        onClick={() => onPersonFilter(null)}
        className={`min-h-10 shrink-0 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
          personFilter === null ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
        }`}
      >
        {t("personFilter.all")}
      </button>
      {members.map((member) => (
        <button
          key={member.id}
          type="button"
          aria-pressed={personFilter === member.id}
          onClick={() => onPersonFilter(member.id)}
          className={`min-h-10 shrink-0 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
            personFilter === member.id ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
          }`}
        >
          {memberLabel(locale, member.name)}
        </button>
      ))}
    </div>
  );
}

function ViewButton({
  pressed,
  label,
  onClick,
}: {
  pressed: boolean;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      onClick={onClick}
      className={`min-h-10 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
        pressed ? "bg-card text-ink shadow-sm" : "text-ink/75 hover:text-ink"
      }`}
    >
      {label}
    </button>
  );
}
