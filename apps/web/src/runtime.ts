import { isRole, type Role } from "./roles";

export type VaultState = "needs_setup" | "locked" | "unlocked";

export type VaultKeyMode = "local_password" | "openbao_kms";

export interface SessionUser {
  id: string;
  username: string;
  displayName: string;
  role: Role;
  authMode: "local" | "oidc" | "both";
  email: string | null;
}

export interface HealthStatus {
  ok: boolean;
  state: VaultState;
  authenticated: boolean;
  hasExistingData: boolean;
  authRequired: boolean;
  oidcEnabled: boolean;
  oidcProviderName: string | null;
  user: SessionUser | null;
  vaultKeyMode: VaultKeyMode;
  openbaoAvailable: boolean;
}

function parseSessionUser(value: unknown): SessionUser | null {
  if (typeof value !== "object" || value === null) {
    return null;
  }
  const record = value as Record<string, unknown>;
  const role = isRole(record.role) ? record.role : null;
  const authMode =
    record.authMode === "local" || record.authMode === "oidc" || record.authMode === "both" ? record.authMode : null;
  if (
    typeof record.id !== "string" ||
    typeof record.username !== "string" ||
    typeof record.displayName !== "string" ||
    role === null ||
    authMode === null
  ) {
    return null;
  }
  return {
    id: record.id,
    username: record.username,
    displayName: record.displayName,
    role,
    authMode,
    email: typeof record.email === "string" && record.email.length > 0 ? record.email : null,
  };
}

function asVaultKeyMode(value: unknown): VaultKeyMode {
  return value === "openbao_kms" ? "openbao_kms" : "local_password";
}

function asVaultState(value: unknown): VaultState {
  if (value === "needs_setup" || value === "locked" || value === "unlocked") {
    return value;
  }
  return "unlocked";
}

/** Status that the server reports, also in the answer to a sign-in. */
export function parseHealth(body: Record<string, unknown>): HealthStatus {
  const provider = body.oidcProviderName;
  return {
    ok: body.ok === true,
    state: asVaultState(body.state),
    authenticated: body.authenticated === true,
    hasExistingData: body.hasExistingData === true,
    authRequired: body.authRequired === true,
    oidcEnabled: body.oidcEnabled === true,
    oidcProviderName: typeof provider === "string" && provider.length > 0 ? provider : null,
    user: parseSessionUser(body.user),
    vaultKeyMode: asVaultKeyMode(body.vaultKeyMode),
    openbaoAvailable: body.openbaoAvailable === true,
  };
}

/** Probe the home-network server. Returns null when `/api/health` is unreachable. */
export async function probeHealth(): Promise<HealthStatus | null> {
  try {
    const response = await fetch("/api/health", { credentials: "same-origin" });
    if (!response.ok) {
      return null;
    }
    const body = (await response.json()) as Record<string, unknown>;
    return typeof body.ok === "boolean" ? parseHealth(body) : null;
  } catch {
    return null;
  }
}
