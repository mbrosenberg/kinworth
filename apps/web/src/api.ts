import type { Role } from "./roles";
import { parseHealth, probeHealth, type HealthStatus, type VaultKeyMode } from "./runtime";
import type {
  CashEntry,
  AccountInput,
  AccountUpdate,
  BrokerAccountKey,
  LedgerAccountView,
  CashLineView,
  CashflowCategory,
  CashflowCategoryInput,
  CashflowCategoryUpdate,
  CashflowView,
  CommandFailure,
  CryptoHoldingView,
  CryptoInput,
  Dashboard,
  DepotHistory,
  DepotHistoryQuery,
  FamilyMember,
  ImportPreview,
  ImportReport,
  InstrumentTickerInput,
  IsinAliasInput,
  IsinAliasView,
  ListingView,
  ManualItemInput,
  ManualItemView,
  ManualPriceInput,
  ManualPriceTarget,
  MemberIncomeInput,
  MemberIncomeView,
  HistoryImportReport,
  InstitutionView,
  DeleteImpact,
  AllocationTarget,
  AnalysisRange,
  InvestmentAnalysis,
  SecurityProfileInput,
  PensionPlan,
  PensionPlanInput,
  Pillar2AnnualEntry,
  PlanningView,
  HistoryStatus,
  NetWorthSnapshot,
  WealthHistory,
  PositionDetail,
  PositionQuery,
  RecurringExpenseInput,
  RecurringExpenseView,
  RecurringSavingInput,
  RecurringSavingView,
  RecurringTaxInput,
  RecurringTaxView,
  RefreshReport,
  SavingGoal,
  SavingGoalInput,
} from "./types";

export type RuntimeMode = "web" | "preview" | "unavailable";

export interface LoadedClient {
  client: LedgerClient;
  preview: boolean;
  mode: RuntimeMode;
  health: HealthStatus | null;
}

export interface LedgerClient {
  loadDashboard(scope: string | null): Promise<Dashboard>;
  setAccountCash(accountKey: string, currency: string, amount: string): Promise<CashLineView>;
  createAccount(input: AccountInput): Promise<LedgerAccountView>;
  updateAccount(accountKey: string, input: AccountUpdate): Promise<LedgerAccountView>;
  deleteAccount(accountKey: string): Promise<DeleteImpact>;
  previewAccountDelete(accountKey: string): Promise<DeleteImpact>;
  upsertPillar2Entry(accountKey: string, year: number, valueChf: string): Promise<Pillar2AnnualEntry>;
  deletePillar2Entry(accountKey: string, year: number): Promise<void>;
  saveCashEntry(accountKey: string, entry: CashEntry): Promise<CashLineView>;
  deleteCashEntry(accountKey: string, currency: string, validFrom: string): Promise<void>;
  createInstitution(name: string): Promise<InstitutionView>;
  renameInstitution(id: number, name: string): Promise<InstitutionView>;
  deleteInstitution(id: number): Promise<DeleteImpact>;
  previewInstitutionDelete(id: number): Promise<DeleteImpact>;
  createCrypto(input: CryptoInput): Promise<CryptoHoldingView>;
  updateCrypto(id: number, input: CryptoInput): Promise<CryptoHoldingView>;
  deleteCrypto(id: number): Promise<void>;
  setCryptoPrice(symbol: string, price: string, currency: string, date: string): Promise<void>;
  getPositionDetail(query: PositionQuery): Promise<PositionDetail>;
  refreshPrices(): Promise<RefreshReport>;
  listHistory(ownerId?: number | null): Promise<NetWorthSnapshot[]>;
  listWealthHistory(ownerId?: number | null): Promise<WealthHistory>;
  listDepotHistory(query?: DepotHistoryQuery): Promise<DepotHistory>;
  refreshDepotHistory(query?: DepotHistoryQuery): Promise<DepotHistory>;
  recordSnapshot(options?: { monthlyCheckin?: boolean; note?: string }): Promise<NetWorthSnapshot>;
  historyStatus(): Promise<HistoryStatus>;
  importHistory(csv: string): Promise<HistoryImportReport>;
  setInstrumentTicker(input: InstrumentTickerInput): Promise<ListingView>;
  setManualPrice(input: ManualPriceInput): Promise<void>;
  /** Remove a manual price override. The latest automatic quote applies again. */
  clearManualPrice(target: ManualPriceTarget): Promise<void>;
  listIsinAliases(): Promise<IsinAliasView[]>;
  upsertIsinAlias(input: IsinAliasInput): Promise<IsinAliasView>;
  deleteIsinAlias(fromIsin: string): Promise<void>;
  createFamilyMember(name: string): Promise<FamilyMember>;
  renameFamilyMember(id: number, name: string): Promise<FamilyMember>;
  deleteFamilyMember(id: number): Promise<void>;
  createManualItem(input: ManualItemInput): Promise<ManualItemView>;
  updateManualItem(id: number, input: ManualItemInput): Promise<ManualItemView>;
  deleteManualItem(id: number): Promise<void>;
  loadCashflow(): Promise<CashflowView>;
  upsertMemberIncome(memberId: number, input: MemberIncomeInput): Promise<MemberIncomeView>;
  createExpense(input: RecurringExpenseInput): Promise<RecurringExpenseView>;
  updateExpense(id: number, input: RecurringExpenseInput): Promise<RecurringExpenseView>;
  deleteExpense(id: number): Promise<void>;
  createCashflowCategory(input: CashflowCategoryInput): Promise<CashflowCategory>;
  updateCashflowCategory(slug: string, input: CashflowCategoryUpdate): Promise<CashflowCategory>;
  deleteCashflowCategory(slug: string, reassignTo?: string): Promise<void>;
  createSaving(input: RecurringSavingInput): Promise<RecurringSavingView>;
  updateSaving(id: number, input: RecurringSavingInput): Promise<RecurringSavingView>;
  deleteSaving(id: number): Promise<void>;
  createTax(input: RecurringTaxInput): Promise<RecurringTaxView>;
  updateTax(id: number, input: RecurringTaxInput): Promise<RecurringTaxView>;
  deleteTax(id: number): Promise<void>;
  importCsv(accountKey: BrokerAccountKey, file?: File | null): Promise<ImportReport | null>;
  previewCsv(accountKey: BrokerAccountKey, file?: File | null): Promise<ImportPreview | null>;
  loadAnalysis(range: AnalysisRange, ownerId: number | null): Promise<InvestmentAnalysis>;
  saveSecurityProfile(isin: string, input: SecurityProfileInput): Promise<void>;
  saveAllocationTargets(targets: AllocationTarget[]): Promise<AllocationTarget[]>;
  loadPlanning(): Promise<PlanningView>;
  createSavingGoal(input: SavingGoalInput): Promise<SavingGoal>;
  updateSavingGoal(id: number, input: SavingGoalInput): Promise<SavingGoal>;
  deleteSavingGoal(id: number): Promise<void>;
  savePensionPlan(memberId: number, input: PensionPlanInput): Promise<PensionPlan>;
  loadProjectionHorizon(): Promise<{ horizonYears: number; persisted: boolean }>;
  saveProjectionHorizon(horizonYears: number): Promise<{ horizonYears: number; persisted: boolean }>;
}

export async function loadClient(): Promise<LoadedClient> {
  const health = await probeHealth();
  if (health?.ok) {
    return { client: httpClient, preview: false, mode: "web", health };
  }
  if (import.meta.env.DEV) {
    const { createPreviewClient } = await import("./preview");
    return { client: createPreviewClient(), preview: true, mode: "preview", health: null };
  }
  return { client: unavailableClient, preview: false, mode: "unavailable", health: null };
}

async function readAuthBody(response: Response): Promise<Record<string, unknown>> {
  const text = await response.text();
  if (!text) {
    return {};
  }
  try {
    return JSON.parse(text) as Record<string, unknown>;
  } catch {
    return {};
  }
}

type SessionListener = () => void;
let sessionListener: SessionListener | null = null;

/** Be told when the server no longer knows this session or has locked the ledger. Returns the way out. */
export function onSessionLost(listener: SessionListener): () => void {
  sessionListener = listener;
  return () => {
    if (sessionListener === listener) {
      sessionListener = null;
    }
  };
}

/** A wrong password also answers with 401, so the code decides and not the status. */
function noticeLostSession(code: unknown): void {
  if (code === "unauthorized" || code === "locked") {
    sessionListener?.();
  }
}

/** Failure from an error response. `fallback` names the cause when the server sent no code. */
function apiFailure(body: Record<string, unknown>, fallback: string): CommandFailure {
  return {
    code: typeof body.code === "string" ? body.code : fallback,
    detail: typeof body.detail === "string" ? body.detail : "",
  };
}

async function authPost(
  path: string,
  fallback: string,
  payload?: unknown,
): Promise<Record<string, unknown>> {
  const response = await fetch(`/api/auth/${path}`, {
    method: "POST",
    credentials: "same-origin",
    ...(payload === undefined
      ? {}
      : { headers: { "Content-Type": "application/json" }, body: JSON.stringify(payload) }),
  });
  const body = await readAuthBody(response);
  if (!response.ok) {
    throw apiFailure(body, fallback);
  }
  return body;
}

export async function setupVault(
  password: string,
  passwordConfirm: string,
  setupCode: string,
  mode: "local_password" | "openbao_kms" = "local_password",
  overwriteKey = false,
): Promise<{ recoveryKey: string }> {
  const payload = { password, passwordConfirm, setupCode, mode, overwriteKey };
  const body = await authPost("setup", "invalid_request", payload);
  return { recoveryKey: typeof body.recoveryKey === "string" ? body.recoveryKey : "" };
}

export async function login(password: string, username?: string): Promise<HealthStatus> {
  const payload: { password: string; username?: string } = { password };
  if (username && username.trim().length > 0) {
    payload.username = username.trim();
  }
  const body = await authPost("login", "invalid_password", payload);
  return parseHealth(body);
}

export async function recoverVault(recoveryKey: string, newPassword: string): Promise<{ recoveryKey: string }> {
  const body = await authPost("recover", "invalid_recovery_key", { recoveryKey, newPassword });
  return { recoveryKey: typeof body.recoveryKey === "string" ? body.recoveryKey : "" };
}

export async function changePassword(currentPassword: string, newPassword: string): Promise<void> {
  await authPost("change-password", "invalid_password", { currentPassword, newPassword });
}

export async function retryOpenBaoUnlock(): Promise<HealthStatus> {
  const body = await authPost("openbao-unlock", "openbao_locked");
  return parseHealth(body);
}

export function lockVault(): Promise<void> {
  return endSession("lock");
}

export function logout(): Promise<void> {
  return endSession("logout");
}

/** Fails when the server refuses, because the session and the ledger are still open then. */
async function endSession(path: "lock" | "logout"): Promise<void> {
  try {
    await authPost(path, "generic");
  } catch (err) {
    noticeLostSession(readFailure(err).code);
    throw err;
  }
}

/** Start OIDC login and return the identity-provider authorization URL. */
export async function startOidcLogin(): Promise<string> {
  const body = await authPost("oidc/start", "oidc_failed");
  const authorizationUrl = typeof body.authorizationUrl === "string" ? body.authorizationUrl : "";
  if (authorizationUrl.length === 0) {
    throw { code: "oidc_failed", detail: "" };
  }
  return authorizationUrl;
}

export interface AdminUser {
  id: string;
  username: string;
  displayName: string;
  role: Role;
  authMode: "local" | "oidc" | "both";
  oidcSubject: string | null;
  oidcEmail: string | null;
  isActive: boolean;
  isBreakGlass: boolean;
}

export interface AdminUserInput {
  username: string;
  displayName: string;
  role: Role;
  authMode: "local" | "oidc" | "both";
  password?: string;
  oidcSubject?: string;
  oidcEmail?: string;
  isBreakGlass?: boolean;
}

export interface AdminSettings {
  oidcEnabled: boolean;
  oidcProviderName: string;
  refreshIntervalHours: number;
  snapshotEnabled: boolean;
  snapshotTime: string;
  snapshotTz: string;
  oidcConfigured: boolean;
  /** Where the identity provider comes from. The environment wins and is read-only here. */
  oidcSource: "environment" | "settings" | null;
  oidcCallbackUrl: string | null;
  issuerUrl: string | null;
  internalIssuerUrl: string | null;
  clientId: string | null;
  oidcAdminGroups: string[];
  oidcMemberGroups: string[];
  oidcViewerGroups: string[];
  oidcAllowedEmails: string[];
  oidcGroupMapping: boolean;
}

/** Settings of the server. Fields of single sign-on that are missing keep their value. */
export type AdminSettingsWritable = Pick<
  AdminSettings,
  "refreshIntervalHours" | "snapshotEnabled" | "snapshotTime" | "snapshotTz"
> &
  Partial<Pick<AdminSettings, "oidcEnabled" | "oidcProviderName">>;

export interface AdminSsoProvider {
  issuerUrl: string;
  internalIssuerUrl: string;
  clientId: string;
  /** Empty keeps the stored secret. The server never returns it. */
  clientSecret: string;
  adminGroups: string[];
  memberGroups: string[];
  viewerGroups: string[];
  allowedEmails: string[];
}

export interface AdminSsoTest {
  ok: boolean;
  status: "ok" | "credentials_unchecked" | "credentials_rejected" | "provider_unusable";
  detail?: string;
}

export interface AdminOpenBao {
  enabled: boolean;
  address: string;
  mount: string;
  secretPath: string;
  authMode: "approle" | "token";
  roleId: string | null;
  hasSecret: boolean;
  autoUnlockedOnBoot: boolean;
  status: "connected" | "sealed" | "unreachable" | "unconfigured";
  statusMessage: string;
  vaultKeyMode: VaultKeyMode;
  recoveryKey?: string;
}

export interface AdminOpenBaoInput {
  address: string;
  mount: string;
  secretPath: string;
  authMode: "approle" | "token";
  roleId?: string;
  secretId?: string;
  token?: string;
}

export interface AdminOpenBaoTest {
  ok: boolean;
  sealed: boolean;
  initialized: boolean;
  message: string;
}

/** One event of the audit log. Codes this version does not know are shown as they are. */
export interface AuditEntry {
  id: number;
  at: string;
  actorId: string | null;
  /** Username at that time. Missing when the server acted by itself. */
  actor: string | null;
  action: string;
  outcome: string;
  target: string | null;
  client: string | null;
  forwardedFor: string | null;
  detail: string | null;
}

export interface AuditPage {
  entries: AuditEntry[];
  nextBefore: number | null;
}

function adminRequest<T>(path: string, init?: RequestInit): Promise<T> {
  return request<T>(path, init, "invalid_request");
}

export async function listAdminUsers(): Promise<AdminUser[]> {
  const body = await adminRequest<{ users: AdminUser[] }>("/api/admin/users");
  return body.users ?? [];
}

export async function createAdminUser(input: AdminUserInput): Promise<AdminUser> {
  return adminRequest<AdminUser>("/api/admin/users", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function updateAdminUser(id: string, input: Partial<AdminUserInput> & { isActive?: boolean }): Promise<AdminUser> {
  return adminRequest<AdminUser>(`/api/admin/users/${id}`, {
    method: "PATCH",
    body: JSON.stringify(input),
  });
}

export async function setAdminUserPassword(id: string, password: string): Promise<AdminUser> {
  return adminRequest<AdminUser>(`/api/admin/users/${id}/password`, {
    method: "POST",
    body: JSON.stringify({ password }),
  });
}

export async function deleteAdminUser(id: string): Promise<void> {
  await adminRequest(`/api/admin/users/${id}`, { method: "DELETE" });
}

export async function loadAdminSettings(): Promise<AdminSettings> {
  return adminRequest<AdminSettings>("/api/admin/settings");
}

export async function saveAdminSettings(input: AdminSettingsWritable): Promise<AdminSettings> {
  return adminRequest<AdminSettings>("/api/admin/settings", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function saveAdminSso(
  input: AdminSsoProvider & { enabled: boolean; providerName: string },
): Promise<AdminSettings> {
  return adminRequest<AdminSettings>("/api/admin/sso", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function removeAdminSso(): Promise<AdminSettings> {
  return adminRequest<AdminSettings>("/api/admin/sso", { method: "DELETE" });
}

export async function testAdminSso(input: AdminSsoProvider): Promise<AdminSsoTest> {
  return adminRequest<AdminSsoTest>("/api/admin/sso/test", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

/** Newest entries first. `before` continues after an earlier page. */
export async function loadAuditLog(before?: number): Promise<AuditPage> {
  return adminRequest<AuditPage>(`/api/admin/audit${before === undefined ? "" : `?before=${before}`}`);
}

export async function loadAdminOpenBao(): Promise<AdminOpenBao> {
  return adminRequest<AdminOpenBao>("/api/admin/openbao");
}

export async function testAdminOpenBao(input: AdminOpenBaoInput): Promise<AdminOpenBaoTest> {
  return adminRequest<AdminOpenBaoTest>("/api/admin/openbao/test", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export async function enableAdminOpenBao(input: AdminOpenBaoInput, overwriteKey = false): Promise<AdminOpenBao> {
  return adminRequest<AdminOpenBao>("/api/admin/openbao/enable", {
    method: "POST",
    body: JSON.stringify({ ...input, overwriteKey }),
  });
}

export async function disableAdminOpenBao(
  force = false,
  password?: string,
  passwordConfirm?: string,
): Promise<AdminOpenBao> {
  return adminRequest<AdminOpenBao>("/api/admin/openbao/disable", {
    method: "POST",
    body: JSON.stringify({ force, confirm: true, password, passwordConfirm }),
  });
}

export type ExportFile = "holdings" | "cash" | "net-worth" | "cash-flow" | "other-assets" | "planning" | "allocation";

/** One CSV file with the records of the ledger. */
export function downloadExport(file: ExportFile): Promise<void> {
  return download(`/api/export/${file}`, `kinworth-${file}.csv`);
}

/** The transactions of one depot, in the columns that the import reads. */
export function downloadTransactions(accountKey: string): Promise<void> {
  return download(
    `/api/export/transactions?accountKey=${encodeURIComponent(accountKey)}`,
    "kinworth-transactions.csv",
  );
}

export function downloadAdminBackup(): Promise<void> {
  return download("/api/admin/backup", "kinworth-backup.tar");
}

/** Fetch a file and hand it to the browser under the name that the server gave it. */
async function download(path: string, fallbackName: string): Promise<void> {
  const response = await fetch(path, { credentials: "same-origin" });
  if (!response.ok) {
    const body = await readAuthBody(response);
    noticeLostSession(body.code);
    throw apiFailure(body, "invalid_request");
  }
  const blob = await response.blob();
  const disposition = response.headers.get("Content-Disposition") ?? "";
  const match = disposition.match(/filename="([^"]+)"/);
  const filename = match?.[1] ?? fallbackName;
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.click();
  URL.revokeObjectURL(url);
}

export interface AdminBackupSettings {
  enabled: boolean;
  time: string;
  keep: number;
}

export interface AdminBackups extends AdminBackupSettings {
  timezone: string;
  folder: string;
  /** False in the test mode without a login, where the ledger is readable as well. */
  encrypted: boolean;
  lastResult: { ok: boolean; at: string; detail: string | null } | null;
  /** There are backups, but none from the last 48 hours. */
  overdue: boolean;
  backups: { name: string; at: string; size: number }[];
}

export async function loadAdminBackups(): Promise<AdminBackups> {
  return adminRequest<AdminBackups>("/api/admin/backups");
}

export async function saveAdminBackups(input: AdminBackupSettings): Promise<AdminBackups> {
  return adminRequest<AdminBackups>("/api/admin/backups", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function runAdminBackup(): Promise<AdminBackups> {
  return adminRequest<AdminBackups>("/api/admin/backups", { method: "POST" });
}

export interface AdminReceiver {
  enabled: boolean;
  kind: "ntfy" | "webhook";
  address: string;
}

export interface AdminNotifications extends AdminReceiver {
  hasToken: boolean;
  failing: boolean;
}

/** Without a token the server keeps the stored one. An empty token removes it. */
export type AdminNotificationsInput = AdminReceiver & { token?: string };

export interface AdminNotificationTest {
  ok: boolean;
  status: "sent" | "rejected" | "unreachable";
  httpStatus?: number;
}

export async function loadAdminNotifications(): Promise<AdminNotifications> {
  return adminRequest<AdminNotifications>("/api/admin/notifications");
}

export async function saveAdminNotifications(input: AdminNotificationsInput): Promise<AdminNotifications> {
  return adminRequest<AdminNotifications>("/api/admin/notifications", {
    method: "PUT",
    body: JSON.stringify(input),
  });
}

export async function testAdminNotifications(input: AdminNotificationsInput): Promise<AdminNotificationTest> {
  return adminRequest<AdminNotificationTest>("/api/admin/notifications/test", {
    method: "POST",
    body: JSON.stringify(input),
  });
}

export function readFailure(err: unknown): CommandFailure {
  if (typeof err === "string") {
    try {
      return readFailure(JSON.parse(err) as unknown);
    } catch {
      return { code: "generic", detail: err };
    }
  }
  if (typeof err === "object" && err !== null && "code" in err) {
    const record = err as { code?: unknown; detail?: unknown };
    return {
      code: typeof record.code === "string" ? record.code : "generic",
      detail: typeof record.detail === "string" ? record.detail : "",
    };
  }
  return { code: "generic", detail: "" };
}

/** `fallback` names the cause when the server sent no code. */
async function request<T>(path: string, init?: RequestInit, fallback = "generic"): Promise<T> {
  const response = await fetch(path, {
    credentials: "same-origin",
    ...init,
    headers: {
      ...(init?.body ? { "Content-Type": "application/json" } : {}),
      ...init?.headers,
    },
  });
  if (response.status === 204) {
    return undefined as T;
  }
  const text = await response.text();
  const body = text.length > 0 ? (JSON.parse(text) as unknown) : null;
  if (!response.ok) {
    const failure = apiFailure((body ?? {}) as Record<string, unknown>, fallback);
    noticeLostSession(failure.code);
    throw failure;
  }
  return body as T;
}

function ownerQuery(ownerId?: number | null): string {
  return ownerId == null ? "" : `?ownerId=${encodeURIComponent(String(ownerId))}`;
}

function cashEntryPath(accountKey: string, currency: string, validFrom: string): string {
  const parts = [accountKey, "cash-history", currency, validFrom].map(encodeURIComponent);
  return `/api/accounts/${parts.join("/")}`;
}

function depotHistoryQuery(query?: DepotHistoryQuery): string {
  const params = new URLSearchParams();
  if (query?.ownerId != null) {
    params.set("ownerId", String(query.ownerId));
  }
  if (query?.category) {
    params.set("category", query.category);
  }
  if (query?.accountId != null) {
    params.set("accountId", String(query.accountId));
  }
  if (query?.accountKey) {
    params.set("accountKey", query.accountKey);
  }
  if (query?.range) {
    params.set("range", query.range);
  }
  const text = params.toString();
  return text ? `?${text}` : "";
}

const httpClient: LedgerClient = {
  loadDashboard(scope) {
    const query = scope ? `?accountKey=${encodeURIComponent(scope)}` : "";
    return request<Dashboard>(`/api/portfolio${query}`);
  },
  setAccountCash(accountKey, currency, amount) {
    return request<CashLineView>("/api/cash-balances", {
      method: "PUT",
      body: JSON.stringify({ accountKey, currency, amount }),
    });
  },
  createAccount(input) {
    return request<LedgerAccountView>("/api/accounts", {
      method: "POST",
      body: JSON.stringify(input),
    });
  },
  updateAccount(accountKey, input) {
    return request<LedgerAccountView>(`/api/accounts/${encodeURIComponent(accountKey)}`, {
      method: "PATCH",
      body: JSON.stringify(input),
    });
  },
  deleteAccount(accountKey) {
    return request<DeleteImpact>(`/api/accounts/${encodeURIComponent(accountKey)}`, {
      method: "DELETE",
    });
  },
  previewAccountDelete(accountKey) {
    return request<DeleteImpact>(`/api/accounts/${encodeURIComponent(accountKey)}/delete-preview`);
  },
  upsertPillar2Entry(accountKey, year, valueChf) {
    return request<Pillar2AnnualEntry>(
      `/api/accounts/${encodeURIComponent(accountKey)}/pillar2-entries/${year}`,
      {
        method: "PUT",
        body: JSON.stringify({ valueChf }),
      },
    );
  },
  deletePillar2Entry(accountKey, year) {
    return request<void>(`/api/accounts/${encodeURIComponent(accountKey)}/pillar2-entries/${year}`, {
      method: "DELETE",
    });
  },
  saveCashEntry(accountKey, entry) {
    return request<CashLineView>(cashEntryPath(accountKey, entry.currency, entry.validFrom), {
      method: "PUT",
      body: JSON.stringify({ amount: entry.amount }),
    });
  },
  deleteCashEntry(accountKey, currency, validFrom) {
    return request<void>(cashEntryPath(accountKey, currency, validFrom), { method: "DELETE" });
  },
  createInstitution(name) {
    return request<InstitutionView>("/api/institutions", {
      method: "POST",
      body: JSON.stringify({ name }),
    });
  },
  renameInstitution(id, name) {
    return request<InstitutionView>(`/api/institutions/${id}`, {
      method: "PATCH",
      body: JSON.stringify({ name }),
    });
  },
  deleteInstitution(id) {
    return request<DeleteImpact>(`/api/institutions/${id}`, { method: "DELETE" });
  },
  previewInstitutionDelete(id) {
    return request<DeleteImpact>(`/api/institutions/${id}/delete-preview`);
  },
  createCrypto(input) {
    return request<CryptoHoldingView>("/api/crypto", {
      method: "POST",
      body: JSON.stringify(input),
    });
  },
  updateCrypto(id, input) {
    return request<CryptoHoldingView>(`/api/crypto/${id}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  deleteCrypto(id) {
    return request<void>(`/api/crypto/${id}`, { method: "DELETE" });
  },
  setCryptoPrice(symbol, price, currency, date) {
    return request<void>("/api/prices/manual", {
      method: "PUT",
      body: JSON.stringify({ symbol, price, currency, date }),
    });
  },
  getPositionDetail(query) {
    const params = new URLSearchParams({
      kind: query.kind,
      accountKey: query.accountKey,
      instrument: query.instrument,
    });
    return request<PositionDetail>(`/api/positions/detail?${params.toString()}`);
  },
  refreshPrices() {
    return request<RefreshReport>("/api/prices/refresh", { method: "POST" });
  },
  listHistory(ownerId) {
    return request<NetWorthSnapshot[]>(`/api/history${ownerQuery(ownerId)}`);
  },
  listWealthHistory(ownerId) {
    return request<WealthHistory>(`/api/history/wealth${ownerQuery(ownerId)}`);
  },
  listDepotHistory(query) {
    return request<DepotHistory>(`/api/history/depots${depotHistoryQuery(query)}`);
  },
  refreshDepotHistory(query) {
    return request<DepotHistory>(`/api/history/depots/refresh${depotHistoryQuery(query)}`, { method: "POST" });
  },
  recordSnapshot(options) {
    return request<NetWorthSnapshot>("/api/history/snapshot", {
      method: "POST",
      body: JSON.stringify(options ?? {}),
    });
  },
  historyStatus() {
    return request<HistoryStatus>("/api/history/status");
  },
  importHistory(csv) {
    return request<HistoryImportReport>("/api/history/import", {
      method: "POST",
      body: JSON.stringify({ csv }),
    });
  },
  setInstrumentTicker(input) {
    return request<ListingView>("/api/instruments/ticker", {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  setManualPrice(input) {
    return request<void>("/api/prices/manual", {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  clearManualPrice(target) {
    const params = new URLSearchParams();
    if (target.symbol) {
      params.set("symbol", target.symbol);
    } else if (target.isin) {
      params.set("isin", target.isin);
    }
    return request<void>(`/api/prices/manual?${params.toString()}`, { method: "DELETE" });
  },
  listIsinAliases() {
    return request<IsinAliasView[]>("/api/isin-aliases");
  },
  upsertIsinAlias(input) {
    return request<IsinAliasView>("/api/isin-aliases", {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  deleteIsinAlias(fromIsin) {
    return request<void>(`/api/isin-aliases/${encodeURIComponent(fromIsin)}`, {
      method: "DELETE",
    });
  },
  createFamilyMember(name) {
    return request<FamilyMember>("/api/family-members", {
      method: "POST",
      body: JSON.stringify({ name }),
    });
  },
  renameFamilyMember(id, name) {
    return request<FamilyMember>(`/api/family-members/${id}`, {
      method: "PATCH",
      body: JSON.stringify({ name }),
    });
  },
  deleteFamilyMember(id) {
    return request<void>(`/api/family-members/${id}`, { method: "DELETE" });
  },
  createManualItem(input) {
    return request<ManualItemView>("/api/manual-items", {
      method: "POST",
      body: JSON.stringify(input),
    });
  },
  updateManualItem(id, input) {
    return request<ManualItemView>(`/api/manual-items/${id}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  deleteManualItem(id) {
    return request<void>(`/api/manual-items/${id}`, { method: "DELETE" });
  },
  loadCashflow() {
    return request<CashflowView>("/api/cashflow");
  },
  upsertMemberIncome(memberId, input) {
    return request<MemberIncomeView>(`/api/cashflow/incomes/${memberId}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  createExpense(input) {
    return request<RecurringExpenseView>("/api/cashflow/expenses", {
      method: "POST",
      body: JSON.stringify(input),
    });
  },
  updateExpense(id, input) {
    return request<RecurringExpenseView>(`/api/cashflow/expenses/${id}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  deleteExpense(id) {
    return request<void>(`/api/cashflow/expenses/${id}`, { method: "DELETE" });
  },
  createCashflowCategory(input) {
    return request<CashflowCategory>("/api/cashflow/categories", {
      method: "POST",
      body: JSON.stringify(input),
    });
  },
  updateCashflowCategory(slug, input) {
    return request<CashflowCategory>(`/api/cashflow/categories/${encodeURIComponent(slug)}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  deleteCashflowCategory(slug, reassignTo) {
    const query = reassignTo ? `?reassignTo=${encodeURIComponent(reassignTo)}` : "";
    return request<void>(`/api/cashflow/categories/${encodeURIComponent(slug)}${query}`, {
      method: "DELETE",
    });
  },
  createSaving(input) {
    return request<RecurringSavingView>("/api/cashflow/savings", {
      method: "POST",
      body: JSON.stringify(input),
    });
  },
  updateSaving(id, input) {
    return request<RecurringSavingView>(`/api/cashflow/savings/${id}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  deleteSaving(id) {
    return request<void>(`/api/cashflow/savings/${id}`, { method: "DELETE" });
  },
  createTax(input) {
    return request<RecurringTaxView>("/api/cashflow/taxes", {
      method: "POST",
      body: JSON.stringify(input),
    });
  },
  updateTax(id, input) {
    return request<RecurringTaxView>(`/api/cashflow/taxes/${id}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  deleteTax(id) {
    return request<void>(`/api/cashflow/taxes/${id}`, { method: "DELETE" });
  },
  async importCsv(accountKey, file) {
    if (!file) {
      return null;
    }
    const csv = await file.text();
    return request<ImportReport>("/api/import/csv", {
      method: "POST",
      body: JSON.stringify({
        accountKey,
        csv,
        filename: file.name,
      }),
    });
  },
  async previewCsv(accountKey, file) {
    if (!file) {
      return null;
    }
    const csv = await file.text();
    return request<ImportPreview>("/api/import/preview", {
      method: "POST",
      body: JSON.stringify({
        accountKey,
        csv,
        filename: file.name,
      }),
    });
  },
  loadAnalysis(range, ownerId) {
    const query = new URLSearchParams({ range });
    if (ownerId !== null) {
      query.set("ownerId", String(ownerId));
    }
    return request<InvestmentAnalysis>(`/api/analysis?${query.toString()}`);
  },
  saveSecurityProfile(isin, input) {
    return request<void>(`/api/analysis/securities/${encodeURIComponent(isin)}`, {
      method: "PUT",
      body: JSON.stringify(input),
    });
  },
  saveAllocationTargets(targets) {
    return request<AllocationTarget[]>("/api/analysis/targets", { method: "PUT", body: JSON.stringify({ targets }) });
  },
  loadPlanning() {
    return request<PlanningView>("/api/planning");
  },
  createSavingGoal(input) {
    return request<SavingGoal>("/api/planning/goals", { method: "POST", body: JSON.stringify(input) });
  },
  updateSavingGoal(id, input) {
    return request<SavingGoal>(`/api/planning/goals/${id}`, { method: "PUT", body: JSON.stringify(input) });
  },
  deleteSavingGoal(id) {
    return request<void>(`/api/planning/goals/${id}`, { method: "DELETE" });
  },
  savePensionPlan(memberId, input) {
    return request<PensionPlan>(`/api/planning/people/${memberId}`, { method: "PUT", body: JSON.stringify(input) });
  },
  loadProjectionHorizon() {
    return request<{ horizonYears: number; persisted: boolean }>("/api/projection/horizon");
  },
  saveProjectionHorizon(horizonYears) {
    return request<{ horizonYears: number; persisted: boolean }>("/api/projection/horizon", {
      method: "PUT",
      body: JSON.stringify({ horizonYears }),
    });
  },
};

/** Stands in while no server answers: every method fails the same way. */
const unavailableClient = new Proxy({} as LedgerClient, {
  get: (_target, method) =>
    // A promise resolving to the client asks it for `then` first.
    method === "then" ? undefined : () => Promise.reject({ code: "unavailable", detail: "" }),
});
