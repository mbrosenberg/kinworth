import { useId, useState } from "react";

import { useI18n, type MessageKey } from "../i18n";
import { useDismissableMenu } from "./useDismissableMenu";

const ACTIONS: Array<{ id: "import" | "manual" | "monthly"; label: MessageKey }> = [
  { id: "import", label: "wealthHome.actionImport" },
  { id: "manual", label: "wealthHome.actionManual" },
  { id: "monthly", label: "wealthHome.actionMonthly" },
];

export function WealthActionMenu({
  onImport,
  onManual,
  onMonthly,
}: {
  onImport: () => void;
  onManual: () => void;
  onMonthly: () => void;
}) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const rootRef = useDismissableMenu(open, () => setOpen(false));
  const menuId = useId();

  function choose(action: "import" | "manual" | "monthly") {
    setOpen(false);
    if (action === "import") {
      onImport();
      return;
    }
    if (action === "manual") {
      onManual();
      return;
    }
    onMonthly();
  }

  return (
    <div ref={rootRef} className="relative">
      <button
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={menuId}
        onClick={() => setOpen((value) => !value)}
        className="inline-flex min-h-11 items-center rounded-full bg-pine-fill px-3 py-2 text-sm font-semibold text-white hover:bg-pine-fill/90"
      >
        {t("wealthHome.updateCapture")}
      </button>
      {open ? (
        <div
          id={menuId}
          role="menu"
          className="absolute right-0 z-20 mt-2 w-56 rounded-2xl border border-line bg-card p-2 shadow-lg"
        >
          {ACTIONS.map((action) => (
            <button
              key={action.id}
              type="button"
              role="menuitem"
              onClick={() => choose(action.id)}
              className="flex min-h-11 w-full items-center rounded-xl px-3 text-left text-sm font-semibold hover:bg-sand"
            >
              {t(action.label)}
            </button>
          ))}
        </div>
      ) : null}
    </div>
  );
}
