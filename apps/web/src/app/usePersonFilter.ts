import { useEffect, useState } from "react";

import {
  readInitialPersonFilter,
  sanitizedPersonSearch,
  sanitizePersonFilter,
  writeStoredPersonFilter,
} from "../personFilter";
import { filterDashboardForOwner } from "../portfolio";
import type { Dashboard } from "../types";

/** The chosen person, and the dashboard reduced to what belongs to them. */
export function usePersonFilter(dashboard: Dashboard | null) {
  const [chosen, setChosen] = useState<number | null>(() => readInitialPersonFilter());
  const person = dashboard === null ? chosen : sanitizePersonFilter(chosen, dashboard.familyMembers);
  const visibleDashboard =
    dashboard === null || person === null ? dashboard : filterDashboardForOwner(dashboard, person);

  useEffect(() => {
    if (dashboard === null) {
      return;
    }
    const next = sanitizePersonFilter(chosen, dashboard.familyMembers);
    if (next !== chosen) {
      setChosen(next);
    }
    writeStoredPersonFilter(next);
    if (typeof window !== "undefined") {
      const nextSearch = sanitizedPersonSearch(window.location.search, next);
      if (nextSearch !== window.location.search) {
        window.history.replaceState(null, "", `${window.location.pathname}${nextSearch}${window.location.hash}`);
      }
    }
  }, [dashboard, chosen]);

  function changePerson(ownerId: number | null) {
    const next = dashboard === null ? ownerId : sanitizePersonFilter(ownerId, dashboard.familyMembers);
    setChosen(next);
    writeStoredPersonFilter(next);
  }

  return { person, visibleDashboard, changePerson };
}
