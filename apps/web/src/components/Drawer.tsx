import { type ReactNode } from "react";

import { useI18n } from "../i18n";
import { OverlaySheet } from "./OverlaySheet";

export function Drawer({
  title,
  open,
  onClose,
  children,
}: {
  title: string;
  open: boolean;
  onClose: () => void;
  children: ReactNode;
}) {
  const { t } = useI18n();
  return (
    <OverlaySheet open={open} onClose={onClose} closeLabel={t("drawer.close")} ariaLabel={title}>
      <div className="mb-4 flex items-start justify-between gap-4">
        <h2 className="font-serif text-2xl tracking-tight">{title}</h2>
        <button
          type="button"
          onClick={onClose}
          className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-full bg-sand px-3 py-2 text-sm font-semibold text-muted hover:text-ink"
        >
          {t("drawer.close")}
        </button>
      </div>
      {children}
    </OverlaySheet>
  );
}
