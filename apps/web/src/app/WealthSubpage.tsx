import type { ReactNode } from "react";

import { useI18n } from "../i18n";

/** A page below the wealth home, with the way back above its title. */
export function WealthSubpage({ title, onBack, children }: { title: string; onBack: () => void; children: ReactNode }) {
  const { t } = useI18n();
  return (
    <div className="flex min-w-0 flex-col gap-4">
      <button type="button" onClick={onBack} className="w-fit text-sm font-semibold text-muted hover:text-ink">
        ← {t("wealthHome.back")}
      </button>
      <h1 className="font-serif text-3xl tracking-tight">{title}</h1>
      {children}
    </div>
  );
}
