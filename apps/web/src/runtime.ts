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

export function parseSessionUser(value: unknown): SessionUser | null {
  if (typeof value !== "object" || value === null) {
    return null;
  }
  const record = value as Record<string, unknown>;
  const role = isRole(record.role) ? record.role : null;
  const authMode =
    record.authMode === "local" || record.authMode === "oidc" || record.authMode === "both"
      ? record.authMode
      : record.auth_mode === "local" || record.auth_mode === "oidc" || record.auth_mode === "both"
        ? record.auth_mode
        : null;
  const displayName =
    typeof record.displayName === "string"
      ? record.displayName
      : typeof record.display_name === "string"
        ? record.display_name
        : null;
  if (
    typeof record.id !== "string" ||
    typeof record.username !== "string" ||
    displayName === null ||
    role === null ||
    authMode === null
  ) {
    return null;
  }
  const email =
    typeof record.email === "string" && record.email.length > 0
      ? record.email
      : typeof record.oidcEmail === "string" && record.oidcEmail.length > 0
        ? record.oidcEmail
        : typeof record.oidc_email === "string" && record.oidc_email.length > 0
          ? record.oidc_email
          : null;
  return {
    id: record.id,
    username: record.username,
    displayName,
    role,
    authMode,
    email,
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

/** Probe the home-network server. Returns null when `/api/health` is unreachable. */
export async function probeHealth(): Promise<HealthStatus | null> {
  try {
    const response = await fetch("/api/health", { credentials: "same-origin" });
    if (!response.ok) {
      return null;
    }
    const body = (await response.json()) as {
      ok?: unknown;
      state?: unknown;
      authenticated?: unknown;
      hasExistingData?: unknown;
      has_existing_data?: unknown;
      authRequired?: unknown;
      auth_required?: unknown;
      oidcEnabled?: unknown;
      oidc_enabled?: unknown;
      oidcProviderName?: unknown;
      oidc_provider_name?: unknown;
      user?: unknown;
      vaultKeyMode?: unknown;
      vault_key_mode?: unknown;
      openbaoAvailable?: unknown;
      openbao_available?: unknown;
    };
    if (typeof body.ok !== "boolean") {
      return null;
    }
    const provider = body.oidcProviderName ?? body.oidc_provider_name;
    return {
      ok: body.ok,
      state: asVaultState(body.state),
      authenticated: body.authenticated === true,
      hasExistingData: body.hasExistingData === true || body.has_existing_data === true,
      authRequired: body.authRequired === true || body.auth_required === true,
      oidcEnabled: body.oidcEnabled === true || body.oidc_enabled === true,
      oidcProviderName: typeof provider === "string" && provider.length > 0 ? provider : null,
      user: parseSessionUser(body.user),
      vaultKeyMode: asVaultKeyMode(body.vaultKeyMode ?? body.vault_key_mode),
      openbaoAvailable: body.openbaoAvailable === true || body.openbao_available === true,
    };
  } catch {
    return null;
  }
}
