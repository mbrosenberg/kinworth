import { useEffect, useRef, useState, type ReactNode } from "react";

/** Open sheets in the order they were opened, each with its stacking level. The last one is on top. */
const openSheets: Array<{ id: symbol; level: number }> = [];
let overflowBeforeSheets = "";

const BASE_Z_INDEX = 40;
/** Stays below the undo toast and the quick-entry menu. */
const MAX_Z_INDEX = 49;

/**
 * Register a sheet as open. Returns its stacking level.
 *
 * The page stops scrolling when the first sheet opens. Each sheet used to
 * save and restore the body overflow on its own, which left the page locked
 * when two sheets closed in a different order than they opened.
 */
function pushSheet(id: symbol): number {
  if (openSheets.length === 0) {
    overflowBeforeSheets = document.body.style.overflow;
    document.body.style.overflow = "hidden";
  }
  // One above every sheet that is still open, so a closed sheet frees its level.
  const level = openSheets.reduce((highest, sheet) => Math.max(highest, sheet.level), 0) + 1;
  openSheets.push({ id, level });
  return level;
}

function removeSheet(id: symbol): void {
  const index = openSheets.findIndex((sheet) => sheet.id === id);
  if (index >= 0) {
    openSheets.splice(index, 1);
  }
  if (openSheets.length === 0) {
    document.body.style.overflow = overflowBeforeSheets;
  }
}

function isTopSheet(id: symbol): boolean {
  return openSheets[openSheets.length - 1]?.id === id;
}

const FOCUSABLE =
  "a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), summary, [tabindex]:not([tabindex='-1'])";

/** Keep Tab inside the sheet. The undo toast lies above every sheet, so it stays in reach. */
function keepFocusInside(event: KeyboardEvent, panel: HTMLElement): void {
  const stops: HTMLElement[] = [];
  for (const area of [panel, ...document.querySelectorAll(".undo-toast")]) {
    stops.push(...area.querySelectorAll<HTMLElement>(FOCUSABLE));
  }
  const visible = stops.filter((item) => item.getClientRects().length > 0);
  if (visible.length === 0) {
    event.preventDefault();
    return;
  }
  const at = visible.indexOf(document.activeElement as HTMLElement);
  const next = event.shiftKey ? (at <= 0 ? visible.length - 1 : at - 1) : (at + 1) % visible.length;
  event.preventDefault();
  visible[next].focus();
}

/**
 * Slide-over panel with a backdrop.
 *
 * Sheets can stack: an editor opened from the account drawer sits above it.
 * The sheet opened last is drawn on top, whatever its place in the markup,
 * and it alone reacts to Escape. `onEscape` lets a sheet step back inside
 * itself before it closes. The focus moves into the sheet, stays there, and
 * returns to where it was when the sheet closes.
 */
export function OverlaySheet({
  open = true,
  onClose,
  onEscape,
  closeLabel,
  ariaLabel,
  maxWidthClass = "sm:max-w-xl",
  children,
}: {
  open?: boolean;
  onClose: () => void;
  onEscape?: () => void;
  closeLabel: string;
  ariaLabel?: string;
  maxWidthClass?: string;
  children: ReactNode;
}) {
  const panelRef = useRef<HTMLElement>(null);
  const [keyboardInset, setKeyboardInset] = useState(0);
  const [level, setLevel] = useState(1);
  const escapeRef = useRef(onEscape ?? onClose);

  useEffect(() => {
    escapeRef.current = onEscape ?? onClose;
  });

  // Registration depends on `open` alone. The handlers change identity on
  // every render, and registering again would move this sheet to the top.
  useEffect(() => {
    if (!open) {
      return;
    }
    const id = Symbol("overlay-sheet");
    setLevel(pushSheet(id));
    const panel = panelRef.current;
    const before = document.activeElement;
    if (panel && !panel.contains(before)) {
      panel.focus({ preventScroll: true });
    }
    function onKey(event: KeyboardEvent) {
      if (!isTopSheet(id)) {
        return;
      }
      if (event.key === "Escape") {
        escapeRef.current();
      } else if (event.key === "Tab" && panel) {
        keepFocusInside(event, panel);
      }
    }
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("keydown", onKey);
      removeSheet(id);
      if (before instanceof HTMLElement && before.isConnected) {
        before.focus({ preventScroll: true });
      }
    };
  }, [open]);

  useEffect(() => {
    if (!open) {
      return;
    }
    const viewport = window.visualViewport;
    if (!viewport) {
      return;
    }
    const view = viewport;
    function updateInset() {
      const next = Math.max(0, window.innerHeight - view.height - view.offsetTop);
      setKeyboardInset(next);
    }
    updateInset();
    viewport.addEventListener("resize", updateInset);
    viewport.addEventListener("scroll", updateInset);
    return () => {
      viewport.removeEventListener("resize", updateInset);
      viewport.removeEventListener("scroll", updateInset);
    };
  }, [open]);

  useEffect(() => {
    if (!open) {
      return;
    }
    function onFocus(event: FocusEvent) {
      const target = event.target;
      if (!(target instanceof HTMLElement) || !target.matches("input, select, textarea")) {
        return;
      }
      window.setTimeout(() => {
        target.scrollIntoView({ block: "center", inline: "nearest", behavior: "smooth" });
      }, 80);
    }
    const panel = panelRef.current;
    panel?.addEventListener("focusin", onFocus);
    return () => panel?.removeEventListener("focusin", onFocus);
  }, [open]);

  if (!open) {
    return null;
  }

  return (
    <div
      className="fixed inset-0 z-40 flex items-stretch justify-end"
      style={{ zIndex: Math.min(BASE_Z_INDEX + level - 1, MAX_Z_INDEX) }}
    >
      <button type="button" className="absolute inset-0 bg-scrim" aria-label={closeLabel} onClick={onClose} />
      <aside
        ref={panelRef}
        role="dialog"
        tabIndex={-1}
        aria-modal="true"
        aria-label={ariaLabel}
        className={`drawer-sheet outline-none relative z-10 flex h-[100dvh] max-h-[100dvh] w-full flex-col overflow-hidden border-l border-line bg-card shadow-2xl ${maxWidthClass}`}
        style={keyboardInset > 0 ? { paddingBottom: `${keyboardInset}px` } : undefined}
      >
        <div className="min-h-0 flex-1 overflow-y-auto overscroll-contain px-[max(1rem,env(safe-area-inset-left))] py-4 pt-[calc(1rem+env(safe-area-inset-top))] pr-[max(1rem,env(safe-area-inset-right))] pb-[calc(2.5rem+env(safe-area-inset-bottom))] sm:px-6 sm:py-5 sm:pt-5 sm:pb-5">
          {children}
        </div>
      </aside>
    </div>
  );
}
