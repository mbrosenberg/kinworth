/** Shared account labels so every screen names the same depot the same way. */

import { accountLabel, memberLabel, translate, type Locale } from "./i18n";
import type { AccountSnapshot, FamilyMember, ManualRow } from "./types";

export interface AccountDisplaySource {
  key?: string;
  name: string;
  institution?: string | null;
  ownerId?: number | null;
  category?: string;
  kind?: string;
}

/** Institution · account name · person, skipping parts that would repeat. */
export function formatAccountDisplayLabel(
  account: AccountDisplaySource,
  members: FamilyMember[],
  locale: Locale,
): string {
  const institution = account.institution?.trim() ?? "";
  const rawName = accountLabel(locale, account.key ?? account.name, account.name).trim();
  const name = stripRepeatedInstitution(rawName, institution);
  const owner = ownerDisplayName(account.ownerId, members, locale);
  return [institution, name, owner].filter((part) => part.length > 0).join(" · ");
}

export function formatAccountKeyLabel(
  accounts: AccountSnapshot[],
  accountKey: string,
  fallbackName: string,
  members: FamilyMember[],
  locale: Locale,
): string {
  const account = accounts.find((item) => item.key === accountKey);
  if (account) {
    return formatAccountDisplayLabel(account, members, locale);
  }
  return formatAccountDisplayLabel({ key: accountKey, name: fallbackName }, members, locale);
}

/** Manual rows stay short: name and person, with the pillar badge beside them. */
export function formatManualRowLabel(
  item: Pick<ManualRow, "name" | "ownerId">,
  members: FamilyMember[],
  locale: Locale,
): string {
  const owner = ownerDisplayName(item.ownerId, members, locale);
  return [item.name.trim(), owner].filter((part) => part.length > 0).join(" · ");
}

/** Subtle pillar badge shown next to an account name. */
export function accountPillarBadge(
  account: Pick<AccountDisplaySource, "category" | "kind">,
  locale: Locale,
): string {
  if (account.category === "pillar3a") {
    return translate(locale, "accounts.pillar");
  }
  if (account.category === "pillar2") {
    return translate(locale, "accounts.pillar2");
  }
  if (account.kind === "cash") {
    return translate(locale, "accounts.reserve");
  }
  return translate(locale, "accounts.freeShort");
}

export function manualCategoryBadge(category: string, locale: Locale): string {
  if (category === "pillar2") {
    return translate(locale, "manage.categoryPillar2");
  }
  if (category === "real_estate") {
    return translate(locale, "manage.categoryRealEstate");
  }
  if (category === "mortgage") {
    return translate(locale, "manage.categoryMortgage");
  }
  if (category === "debt") {
    return translate(locale, "manage.categoryDebt");
  }
  return translate(locale, "manage.categoryOther");
}

function ownerDisplayName(
  ownerId: number | null | undefined,
  members: FamilyMember[],
  locale: Locale,
): string {
  if (ownerId == null) {
    return "";
  }
  const owner = members.find((member) => member.id === ownerId);
  if (!owner) {
    return "";
  }
  return memberLabel(locale, owner.name);
}

function stripRepeatedInstitution(name: string, institution: string): string {
  if (!institution) {
    return name;
  }
  const prefix = `${institution} · `;
  if (name.toLowerCase().startsWith(prefix.toLowerCase())) {
    return name.slice(prefix.length).trim();
  }
  if (name.toLowerCase() === institution.toLowerCase()) {
    return name;
  }
  return name;
}
