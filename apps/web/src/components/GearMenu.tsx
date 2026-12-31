import { useId, useState } from "react";

import { useI18n } from "../i18n";
import { ROLE_LABELS } from "../roles";
import type { SessionUser } from "../runtime";
import { formatZurichClock, formatZurichDay } from "../timezone";
import { LanguageToggle } from "./LanguageToggle";
import { ThemeToggle } from "./ThemeToggle";
import { useDismissableMenu } from "./useDismissableMenu";

export function GearMenu({
  lastMarketRefreshAt,
  pendingRefresh,
  quotesLive,
  onRefresh,
  onManage,
  onExport,
  onSettings,
  onLockVault,
  onLogout,
  user = null,
  defaultOpen = false,
}: {
  lastMarketRefreshAt: string | null;
  pendingRefresh: boolean;
  quotesLive: boolean;
  /** Left out for someone who may only read, like `onManage` and `onLockVault`. */
  onRefresh?: () => void;
  onManage?: () => void;
  onExport?: () => void;
  onSettings?: () => void;
  onLockVault?: () => void;
  onLogout?: () => void;
  user?: SessionUser | null;
  defaultOpen?: boolean;
}) {
  const { t, locale } = useI18n();
  const [open, setOpen] = useState(defaultOpen);
  const rootRef = useDismissableMenu(open, () => setOpen(false));
  const menuId = useId();
  const shortName = shortDisplayName(user);
  const initials = initialsFor(user);

  return (
    <div ref={rootRef} className="relative">
      <button
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-controls={menuId}
        aria-label={t("header.profile")}
        onClick={() => setOpen((value) => !value)}
        className="relative inline-flex min-h-11 items-center gap-2 rounded-full border border-line bg-card px-2 py-1 text-ink hover:bg-sand"
      >
        <span className="inline-flex h-8 w-8 items-center justify-center rounded-full bg-pine-soft text-xs font-semibold text-pine">
          {initials}
        </span>
        <span className="hidden max-w-[7rem] truncate text-xs font-semibold sm:inline">{shortName}</span>
        <span
          className={`absolute right-1.5 top-1.5 h-2 w-2 rounded-full ${quotesLive ? "bg-pine-fill" : "bg-gold"}`}
          aria-hidden="true"
        />
      </button>
      {open ? (
        <div
          id={menuId}
          role="dialog"
          aria-label={t("header.gearMenu")}
          className="fixed inset-x-3 top-[calc(env(safe-area-inset-top)+4.25rem)] z-50 max-h-[calc(100dvh-env(safe-area-inset-top)-env(safe-area-inset-bottom)-5rem)] overflow-y-auto overscroll-contain rounded-[22px] border border-line bg-card p-4 shadow-lg md:absolute md:inset-x-auto md:right-0 md:top-auto md:mt-2 md:w-[min(22rem,calc(100vw-1.5rem))]"
        >
          <div className="mb-3 flex items-start justify-between gap-3">
            {user ? (
              <div className="min-w-0">
                <p className="truncate font-serif text-xl tracking-tight text-ink">{user.displayName}</p>
                <p className="mt-1 break-all text-sm text-muted">{user.email ?? t("header.emailMissing")}</p>
                <span className="mt-2 inline-flex rounded-full bg-sand px-2 py-1 text-xs font-semibold text-ink">
                  {t(ROLE_LABELS[user.role])}
                </span>
              </div>
            ) : (
              <h2 className="font-serif text-xl tracking-tight">{t("header.gear")}</h2>
            )}
            <button
              type="button"
              onClick={() => setOpen(false)}
              className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-full bg-sand text-muted hover:text-ink"
              aria-label={t("drawer.close")}
            >
              ×
            </button>
          </div>
          <p className="flex items-center gap-2 text-sm font-semibold text-ink">
            <span className={`h-2 w-2 rounded-full ${quotesLive ? "bg-pine-fill" : "bg-gold"}`} />
            {lastMarketRefreshAt
              ? t("header.quotesUpdated", {
                  day: formatZurichDay(locale, lastMarketRefreshAt),
                  time: formatZurichClock(lastMarketRefreshAt),
                })
              : t("header.quotesMissing")}
          </p>
          {onRefresh ? (
            <button
              type="button"
              disabled={pendingRefresh}
              onClick={() => {
                onRefresh();
              }}
              className="mt-3 flex min-h-11 w-full items-center justify-center gap-2 rounded-xl border border-line bg-sand/50 px-3 py-2 text-sm font-semibold text-ink hover:bg-sand disabled:opacity-60"
            >
              {pendingRefresh ? t("header.refreshing") : t("header.refresh")}
            </button>
          ) : null}
          <div className="mt-4 flex items-center justify-between gap-3">
            <p className="text-sm font-semibold">{t("theme.label")}</p>
            <ThemeToggle />
          </div>
          <div className="mt-3 flex items-center justify-between gap-3">
            <p className="text-sm font-semibold">{t("language.label")}</p>
            <LanguageToggle />
          </div>
          {onManage ? (
            <button
              type="button"
              onClick={() => {
                setOpen(false);
                onManage();
              }}
              className="mt-3 flex min-h-11 w-full items-center justify-between rounded-xl px-1 py-2 text-left text-sm font-semibold text-ink hover:bg-sand"
            >
              <span>{t("header.manage")}</span>
              <span aria-hidden="true">›</span>
            </button>
          ) : null}
          {onExport ? (
            <button
              type="button"
              onClick={() => {
                setOpen(false);
                onExport();
              }}
              className="flex min-h-11 w-full items-center justify-between rounded-xl px-1 py-2 text-left text-sm font-semibold text-ink hover:bg-sand"
            >
              <span>{t("export.title")}</span>
              <span aria-hidden="true">›</span>
            </button>
          ) : null}
          {onSettings ? (
            <button
              type="button"
              onClick={() => {
                setOpen(false);
                onSettings();
              }}
              className="flex min-h-11 w-full items-center justify-between rounded-xl px-1 py-2 text-left text-sm font-semibold text-ink hover:bg-sand"
            >
              <span>{t("header.settings")}</span>
              <span aria-hidden="true">›</span>
            </button>
          ) : null}
          {onLockVault ? (
            <button
              type="button"
              onClick={() => {
                setOpen(false);
                onLockVault();
              }}
              className="flex min-h-11 w-full items-center justify-between rounded-xl px-1 py-2 text-left text-sm font-semibold text-ink hover:bg-sand"
            >
              <span>{t("header.lockVault")}</span>
            </button>
          ) : null}
          {onLogout ? (
            <div className="mt-3 border-t border-line pt-3">
              <button
                type="button"
                onClick={() => {
                  setOpen(false);
                  onLogout();
                }}
                className="flex min-h-11 w-full items-center rounded-xl px-1 py-2 text-left text-sm font-semibold text-ink hover:bg-sand"
              >
                {t("header.logout")}
              </button>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function shortDisplayName(user: SessionUser | null): string {
  if (!user) {
    return "K";
  }
  const first = user.displayName.trim().split(/\s+/)[0];
  return first && first.length > 0 ? first : user.username;
}

function initialsFor(user: SessionUser | null): string {
  if (!user) {
    return "K";
  }
  const parts = user.displayName.trim().split(/\s+/).filter(Boolean);
  if (parts.length >= 2) {
    return `${parts[0]![0] ?? ""}${parts[1]![0] ?? ""}`.toUpperCase();
  }
  const source = parts[0] || user.username;
  return source.slice(0, 2).toUpperCase();
}
