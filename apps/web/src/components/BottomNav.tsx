import { useI18n } from "../i18n";
import type { DashboardView } from "./Header";

const ITEMS: {
  id: DashboardView;
  label: "view.wealth" | "view.cashflow" | "view.mortgage" | "view.planning";
}[] = [
  { id: "wealth", label: "view.wealth" },
  { id: "cashflow", label: "view.cashflow" },
  { id: "mortgage", label: "view.mortgage" },
  { id: "planning", label: "view.planning" },
];

export function BottomNav({
  view,
  onView,
  isAdmin = false,
}: {
  view: DashboardView;
  onView: (view: DashboardView) => void;
  isAdmin?: boolean;
}) {
  const { t } = useI18n();
  const items = isAdmin
    ? [...ITEMS, { id: "settings" as const, label: "view.settings" as const }]
    : ITEMS;
  return (
    <nav
      aria-label={t("view.label")}
      className="fixed inset-x-0 bottom-0 z-30 border-t border-line bg-card/95 pb-[env(safe-area-inset-bottom)] pl-[env(safe-area-inset-left)] pr-[env(safe-area-inset-right)] shadow-[0_-8px_24px_rgba(15,23,42,0.08)] backdrop-blur md:hidden"
    >
      <div className={`mx-auto grid max-w-[1280px] ${isAdmin ? "grid-cols-5" : "grid-cols-4"}`}>
        {items.map((item) => {
          const active = view === item.id;
          return (
            <button
              key={item.id}
              type="button"
              aria-current={active ? "page" : undefined}
              onClick={() => onView(item.id)}
              className={`flex min-h-14 flex-col items-center justify-center gap-1 px-1 py-2 text-[11px] font-semibold tracking-wide ${
                active ? "text-pine" : "text-muted"
              }`}
            >
              <NavIcon view={item.id} active={active} />
              <span>{t(item.label)}</span>
            </button>
          );
        })}
      </div>
    </nav>
  );
}

function NavIcon({ view, active }: { view: DashboardView; active: boolean }) {
  if (view === "settings") {
    return (
      <svg viewBox="0 0 24 24" className="h-6 w-6" aria-hidden="true" fill="none" stroke="currentColor" strokeWidth="1.8">
        <circle cx="12" cy="12" r="3" />
        <path d="M12 4.5v2.2M12 17.3v2.2M4.5 12h2.2M17.3 12h2.2M6.4 6.4l1.6 1.6M16 16l1.6 1.6M17.6 6.4 16 8M8 16l-1.6 1.6" strokeLinecap="round" />
      </svg>
    );
  }
  const stroke = active ? "currentColor" : "currentColor";
  if (view === "wealth") {
    return (
      <svg viewBox="0 0 24 24" className="h-6 w-6" aria-hidden="true" fill="none" stroke={stroke} strokeWidth="1.8">
        <path d="M4 19V9.5L12 4l8 5.5V19" strokeLinejoin="round" />
        <path d="M9 19v-6h6v6" strokeLinejoin="round" />
      </svg>
    );
  }
  if (view === "mortgage") {
    return (
      <svg viewBox="0 0 24 24" className="h-6 w-6" aria-hidden="true" fill="none" stroke={stroke} strokeWidth="1.8">
        <path d="M4 11.5 12 5l8 6.5" strokeLinecap="round" strokeLinejoin="round" />
        <path d="M7 10.5V19h10v-8.5" strokeLinejoin="round" />
        <path d="M10 19v-4h4v4" strokeLinejoin="round" />
      </svg>
    );
  }
  if (view === "planning") {
    return (
      <svg viewBox="0 0 24 24" className="h-6 w-6" aria-hidden="true" fill="none" stroke={stroke} strokeWidth="1.8">
        <path d="M4 19V5" strokeLinecap="round" />
        <path d="M4 19h16" strokeLinecap="round" />
        <path d="M7 15c2.5-1 4-4 6-4s3.2 2.2 6 1" strokeLinecap="round" />
      </svg>
    );
  }
  return (
    <svg viewBox="0 0 24 24" className="h-6 w-6" aria-hidden="true" fill="none" stroke={stroke} strokeWidth="1.8">
      <path d="M7 7h10M7 12h10M7 17h6" strokeLinecap="round" />
      <path d="M16 15.5 19 18l-3 2.5" strokeLinecap="round" strokeLinejoin="round" />
    </svg>
  );
}
