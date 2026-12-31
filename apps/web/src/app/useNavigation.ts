import { useState } from "react";

import type { DashboardView } from "../components/Header";
import type { WealthBucketId } from "../pillars";

export type WealthPane = "home" | "positions" | "history" | "analysis" | "manuals" | WealthBucketId;

/** The page that is open. It names nothing from the ledger, because the browser stores it. */
export interface OpenPage {
  view: DashboardView;
  wealthPane: WealthPane;
}

export type Navigation = ReturnType<typeof useNavigation>;

/** Which page is shown. */
export function useNavigation() {
  const [view, setView] = useState<DashboardView>("wealth");
  const [wealthPane, setWealthPane] = useState<WealthPane>("home");
  const [manageHubOpen, setManageHubOpen] = useState(false);
  const [positionsAccountKey, setPositionsAccountKey] = useState<string | null>(null);
  const [expandedPositionId, setExpandedPositionId] = useState<string | null>(null);

  /** Switch the main tab. The wealth tab starts over at its home page. */
  function showView(next: DashboardView) {
    setView(next);
    setWealthPane("home");
    setManageHubOpen(false);
    setExpandedPositionId(null);
    setPositionsAccountKey(null);
  }

  function restore(page: OpenPage) {
    setView(page.view);
    setWealthPane(page.wealthPane);
  }

  /** Open the positions of one account, or of all with `null`. */
  function openPositions(accountKey: string | null) {
    setPositionsAccountKey(accountKey);
    setWealthPane("positions");
  }

  function closePositions() {
    setWealthPane("home");
    setPositionsAccountKey(null);
    setExpandedPositionId(null);
  }

  return {
    view,
    showView,
    restore,
    wealthPane,
    setWealthPane,
    manageHubOpen,
    setManageHubOpen,
    positionsAccountKey,
    openPositions,
    closePositions,
    expandedPositionId,
    setExpandedPositionId,
  };
}
