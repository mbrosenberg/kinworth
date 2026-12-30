import { useEffect, useRef, type RefObject } from "react";

/** True when an event outside or on the keyboard should close an open menu. */
export function shouldDismissMenu(event: {
  type: "keydown" | "pointer";
  key?: string;
  targetInside: boolean;
}): boolean {
  if (event.type === "keydown") {
    return event.key === "Escape";
  }
  return !event.targetInside;
}

/** Close an open menu on Escape or a click outside. Returns the ref for the menu's root. */
export function useDismissableMenu(open: boolean, close: () => void): RefObject<HTMLDivElement | null> {
  const rootRef = useRef<HTMLDivElement>(null);
  const closeRef = useRef(close);
  closeRef.current = close;

  useEffect(() => {
    if (!open) {
      return;
    }
    function onKey(event: KeyboardEvent) {
      if (shouldDismissMenu({ type: "keydown", key: event.key, targetInside: true })) {
        closeRef.current();
      }
    }
    function onPointer(event: MouseEvent) {
      const targetInside = rootRef.current?.contains(event.target as Node) === true;
      if (shouldDismissMenu({ type: "pointer", targetInside })) {
        closeRef.current();
      }
    }
    window.addEventListener("keydown", onKey);
    window.addEventListener("mousedown", onPointer);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mousedown", onPointer);
    };
  }, [open]);

  return rootRef;
}
