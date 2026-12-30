import type { MessageKey } from "./i18n";
import type { SessionUser } from "./runtime";

export const ROLES = ["admin", "member", "viewer"] as const;

export type Role = (typeof ROLES)[number];

export const ROLE_LABELS: Record<Role, MessageKey> = {
  admin: "auth.roleAdmin",
  member: "auth.roleMember",
  viewer: "auth.roleViewer",
};

export function isRole(value: unknown): value is Role {
  return ROLES.some((role) => role === value);
}

/** The server refuses every change by a viewer. The demo has no user and may be edited. */
export function mayEdit(user: SessionUser | null): boolean {
  return user?.role !== "viewer";
}
