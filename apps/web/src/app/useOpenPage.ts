import { useEffect, useRef } from "react";

import type { Navigation, OpenPage } from "./useNavigation";
import type { Session } from "./useSession";

const OPEN_PAGE_ITEM = "kinworth.openPage";

/**
 * Bring somebody back to their page when they sign in again after the session
 * ended. The page belongs to one user, and nobody else gets to see it.
 */
export function useOpenPage({ user, isAdmin, canEdit }: Session, nav: Navigation) {
  const { view, wealthPane } = nav;
  const userId = user?.id ?? null;
  const restoredFor = useRef<string | null>(null);

  // The user is known at the start after a sign-in with a password, and only
  // later after a page load, such as the way back from single sign-on.
  useEffect(() => {
    if (userId === null) {
      return;
    }
    const page = restoredFor.current === userId ? null : readOpenPage(userId);
    restoredFor.current = userId;
    if (page === null) {
      storeOpenPage(userId, { view, wealthPane });
      return;
    }
    // The role may be another one by now.
    nav.restore({
      view: page.view === "settings" && !isAdmin ? "wealth" : page.view,
      wealthPane: page.wealthPane === "manuals" && !canEdit ? "home" : page.wealthPane,
    });
  }, [userId, view, wealthPane]);
}

function storeOpenPage(userId: string, page: OpenPage) {
  window.sessionStorage.setItem(OPEN_PAGE_ITEM, JSON.stringify({ userId, page }));
}

function readOpenPage(userId: string): OpenPage | null {
  const stored = JSON.parse(window.sessionStorage.getItem(OPEN_PAGE_ITEM) ?? "null") as {
    userId: string;
    page: OpenPage;
  } | null;
  return stored?.userId === userId ? stored.page : null;
}

/** After a sign-out or a lock, the next sign-in starts at the home page. */
export function forgetOpenPage() {
  window.sessionStorage.removeItem(OPEN_PAGE_ITEM);
}
