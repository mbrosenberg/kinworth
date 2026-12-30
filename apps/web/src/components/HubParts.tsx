import type { ReactNode } from "react";

export const HUB_INPUT =
  "min-h-11 min-w-0 rounded-xl border border-line bg-card px-3 py-2 text-base sm:text-sm";
export const HUB_PILL_BUTTON =
  "inline-flex min-h-11 items-center rounded-full border border-line px-3 py-2 text-base font-semibold disabled:opacity-60 sm:text-sm";
export const HUB_PRIMARY_BUTTON =
  "min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-base font-semibold text-white disabled:opacity-60 sm:text-sm";
export const HUB_SECONDARY_BUTTON =
  "min-h-11 rounded-xl border border-line px-3 py-2 text-base font-semibold sm:text-sm";

export type BadgeTone = "cash" | "depot" | "wallet" | "free" | "pillar" | "owner";

export function Badge({ children, tone }: { children: string; tone: BadgeTone }) {
  const classes = {
    cash: "bg-sand text-gold",
    depot: "bg-sand text-muted",
    wallet: "bg-clay-soft text-clay",
    free: "bg-sand text-muted",
    pillar: "bg-gold-soft text-gold",
    owner: "bg-pine-soft text-pine",
  }[tone];
  return <span className={`rounded-full px-2 py-0.5 text-xs font-semibold ${classes}`}>{children}</span>;
}

export function IconButton({
  label,
  onClick,
  danger = false,
  disabled = false,
  children,
}: {
  label: string;
  onClick: () => void;
  danger?: boolean;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-label={label}
      disabled={disabled}
      onClick={onClick}
      className={`inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-full border disabled:opacity-60 ${
        danger ? "border-clay-soft text-clay" : "border-line"
      }`}
    >
      {children}
    </button>
  );
}

/** Square confirm button with a check mark, used to save one inline value. */
export function SaveButton({ label, disabled = false }: { label: string; disabled?: boolean }) {
  return (
    <button
      type="submit"
      aria-label={label}
      disabled={disabled}
      className="inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-xl bg-pine-fill text-white disabled:opacity-60"
    >
      ✓
    </button>
  );
}

export function TrashIcon() {
  return (
    <svg aria-hidden="true" viewBox="0 0 24 24" className="h-4 w-4" fill="none" stroke="currentColor" strokeWidth="1.8">
      <path d="M5 7h14" />
      <path d="M10 7V5h4v2" />
      <path d="M8 7l1 12h6l1-12" />
    </svg>
  );
}
