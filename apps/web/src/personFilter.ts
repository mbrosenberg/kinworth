/** Household vs. individual person filter helpers. */

import type { FamilyMember } from "./types";

export const PERSON_FILTER_STORAGE_KEY = "kinworth-person-filter";
export const PERSON_FILTER_QUERY_KEY = "person";
export const HOUSEHOLD_FILTER_VALUE = "haushalt";

/** Members that appear as header pills: people only, never the joint owner. */
export function filterableMembers(members: FamilyMember[]): FamilyMember[] {
  return [...members]
    .filter((member) => member.kind !== "joint")
    .sort((left, right) => left.sortOrder - right.sortOrder);
}

/**
 * Keep a selected person id only when it still belongs to a non-joint member.
 * Joint ids, missing members, and unreadable values fall back to the household.
 */
export function sanitizePersonFilter(
  personFilter: number | null | undefined,
  members: FamilyMember[],
): number | null {
  if (personFilter == null) {
    return null;
  }
  const member = members.find((item) => item.id === personFilter);
  if (!member || member.kind === "joint") {
    return null;
  }
  return personFilter;
}

export function parsePersonFilterValue(value: string | null | undefined): number | null {
  if (value == null) {
    return null;
  }
  const trimmed = value.trim().toLowerCase();
  if (trimmed === "" || trimmed === HOUSEHOLD_FILTER_VALUE || trimmed === "all" || trimmed === "household") {
    return null;
  }
  if (!/^-?\d+$/.test(trimmed)) {
    return null;
  }
  const parsed = Number(trimmed);
  return Number.isInteger(parsed) ? parsed : null;
}

export function serializePersonFilter(personFilter: number | null): string {
  return personFilter === null ? HOUSEHOLD_FILTER_VALUE : String(personFilter);
}

export function readStoredPersonFilter(
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): number | null {
  if (!storage) {
    return null;
  }
  try {
    return parsePersonFilterValue(storage.getItem(PERSON_FILTER_STORAGE_KEY));
  } catch {
    return null;
  }
}

export function writeStoredPersonFilter(
  personFilter: number | null,
  storage: Pick<Storage, "setItem"> | null = defaultStorage(),
): void {
  if (!storage) {
    return;
  }
  try {
    storage.setItem(PERSON_FILTER_STORAGE_KEY, serializePersonFilter(personFilter));
  } catch {
    // Ignore quota or private-mode failures; the in-memory filter still applies.
  }
}

export function readPersonFilterFromSearch(search: string | null | undefined): number | null | undefined {
  if (search == null || search === "") {
    return undefined;
  }
  const params = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  if (!params.has(PERSON_FILTER_QUERY_KEY)) {
    return undefined;
  }
  return parsePersonFilterValue(params.get(PERSON_FILTER_QUERY_KEY));
}

/** Drop or rewrite a stale `person` query value after sanitizing. */
export function sanitizedPersonSearch(search: string, personFilter: number | null): string {
  const params = new URLSearchParams(search.startsWith("?") ? search.slice(1) : search);
  if (!params.has(PERSON_FILTER_QUERY_KEY)) {
    return search.startsWith("?") || search === "" ? search : `?${search}`;
  }
  if (personFilter === null) {
    params.delete(PERSON_FILTER_QUERY_KEY);
  } else {
    params.set(PERSON_FILTER_QUERY_KEY, String(personFilter));
  }
  const next = params.toString();
  return next ? `?${next}` : "";
}

/** URL wins over storage; both are parsed before members are known. */
export function readInitialPersonFilter(
  search: string | null | undefined = defaultSearch(),
  storage: Pick<Storage, "getItem"> | null = defaultStorage(),
): number | null {
  const fromSearch = readPersonFilterFromSearch(search);
  if (fromSearch !== undefined) {
    return fromSearch;
  }
  return readStoredPersonFilter(storage);
}

function defaultStorage(): Storage | null {
  try {
    return typeof localStorage === "undefined" ? null : localStorage;
  } catch {
    return null;
  }
}

function defaultSearch(): string | null {
  return typeof window === "undefined" ? null : window.location.search;
}
