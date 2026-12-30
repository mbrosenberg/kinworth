import { useEffect, useMemo, useState } from "react";

import {
  createAdminUser,
  deleteAdminUser,
  disableAdminOpenBao,
  downloadAdminBackup,
  enableAdminOpenBao,
  listAdminUsers,
  loadAdminOpenBao,
  loadAdminSettings,
  saveAdminSettings,
  setAdminUserPassword,
  testAdminOpenBao,
  updateAdminUser,
  type AdminOpenBao,
  type AdminOpenBaoInput,
  type AdminSettings,
  type AdminSettingsWritable,
  type AdminUser,
  type AdminUserInput,
} from "../api";
import { readFailure } from "../api";
import { useI18n } from "../i18n";

type Section = "users" | "sso" | "vault" | "automation";

const SECTIONS: { id: Section; label: "settings.users" | "settings.sso" | "settings.vault" | "settings.automation" }[] = [
  { id: "users", label: "settings.users" },
  { id: "sso", label: "settings.sso" },
  { id: "vault", label: "settings.vault" },
  { id: "automation", label: "settings.automation" },
];

export function SettingsPage({
  vaultUnlocked,
  initialUsers,
  initialSettings,
  initialOpenBao,
  onChangePassword,
}: {
  vaultUnlocked: boolean;
  initialUsers?: AdminUser[];
  initialSettings?: AdminSettings;
  initialOpenBao?: AdminOpenBao;
  onChangePassword?: () => void;
}) {
  const { t } = useI18n();
  const [section, setSection] = useState<Section>("users");
  const [users, setUsers] = useState<AdminUser[]>(initialUsers ?? []);
  const [settings, setSettings] = useState<AdminSettings | null>(initialSettings ?? null);
  const [toast, setToast] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [editor, setEditor] = useState<"create" | AdminUser | null>(null);
  const [passwordUser, setPasswordUser] = useState<AdminUser | null>(null);

  useEffect(() => {
    if (initialUsers && initialSettings) {
      return;
    }
    let cancelled = false;
    Promise.all([listAdminUsers(), loadAdminSettings()])
      .then(([nextUsers, nextSettings]) => {
        if (!cancelled) {
          setUsers(nextUsers);
          setSettings(nextSettings);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setError(readFailure(err).detail || t("settings.title"));
        }
      });
    return () => {
      cancelled = true;
    };
  }, [initialSettings, initialUsers, t]);

  async function reloadUsers() {
    setUsers(await listAdminUsers());
  }

  return (
    <div className="flex min-w-0 flex-col gap-4 md:flex-row">
      <nav aria-label={t("settings.title")} className="flex gap-2 overflow-x-auto md:w-56 md:flex-col">
        {SECTIONS.map((item) => (
          <button
            key={item.id}
            type="button"
            aria-pressed={section === item.id}
            onClick={() => {
              setSection(item.id);
              setToast(null);
              setError(null);
            }}
            className={`min-h-11 shrink-0 rounded-xl px-3 py-2 text-left text-sm font-semibold ${
              section === item.id ? "bg-pine-soft text-pine" : "bg-card text-ink hover:bg-sand"
            }`}
          >
            {t(item.label)}
          </button>
        ))}
      </nav>
      <section className="min-w-0 flex-1 rounded-2xl border border-line bg-card p-4 shadow-sm">
        <h1 className="font-serif text-2xl text-ink">{t("settings.title")}</h1>
        {error ? (
          <p role="alert" className="mt-3 text-sm text-clay">
            {error}
          </p>
        ) : null}
        {toast ? (
          <p role="status" className="mt-3 rounded-xl bg-pine-soft px-3 py-2 text-sm text-pine">
            {toast}
          </p>
        ) : null}
        {section === "users" ? (
          <UsersPanel
            users={users}
            onCreate={() => setEditor("create")}
            onEdit={(user) => setEditor(user)}
            onPassword={(user) => setPasswordUser(user)}
            onDelete={async (user) => {
              if (!window.confirm(t("settings.confirmDelete"))) {
                return;
              }
              try {
                await deleteAdminUser(user.id);
                await reloadUsers();
                setToast(t("settings.userDeleted"));
              } catch (err) {
                setError(readFailure(err).detail);
              }
            }}
          />
        ) : null}
        {section === "sso" && settings ? (
          <SsoPanel
            settings={settings}
            onSave={async (next) => {
              try {
                const saved = await saveAdminSettings(next);
                setSettings(saved);
                setToast(t("settings.saved"));
              } catch (err) {
                setError(readFailure(err).detail);
              }
            }}
          />
        ) : null}
        {section === "vault" ? (
          <VaultPanel
            vaultUnlocked={vaultUnlocked}
            initialOpenBao={initialOpenBao}
            onChangePassword={onChangePassword}
            onBackup={async () => {
              try {
                await downloadAdminBackup();
                setToast(t("settings.backupStarted"));
              } catch (err) {
                setError(readFailure(err).detail);
              }
            }}
            onToast={(message) => {
              setError(null);
              setToast(message);
            }}
            onError={(message) => {
              setToast(null);
              setError(message);
            }}
          />
        ) : null}
        {section === "automation" && settings ? (
          <AutomationPanel
            settings={settings}
            onSave={async (next) => {
              try {
                const saved = await saveAdminSettings(next);
                setSettings(saved);
                setToast(t("settings.saved"));
              } catch (err) {
                setError(readFailure(err).detail);
              }
            }}
            onInvalid={(message) => setError(message)}
          />
        ) : null}
      </section>
      {editor ? (
        <UserModal
          user={editor === "create" ? null : editor}
          onClose={() => setEditor(null)}
          onSave={async (input) => {
            try {
              if (editor === "create") {
                await createAdminUser(input);
              } else {
                await updateAdminUser(editor.id, input);
              }
              await reloadUsers();
              setEditor(null);
              setToast(t("settings.userSaved"));
            } catch (err) {
              setError(readFailure(err).detail);
            }
          }}
        />
      ) : null}
      {passwordUser ? (
        <PasswordModal
          user={passwordUser}
          onClose={() => setPasswordUser(null)}
          onSave={async (password) => {
            try {
              await setAdminUserPassword(passwordUser.id, password);
              setPasswordUser(null);
              setToast(t("settings.userSaved"));
            } catch (err) {
              setError(readFailure(err).detail);
            }
          }}
        />
      ) : null}
    </div>
  );
}

function UsersPanel({
  users,
  onCreate,
  onEdit,
  onPassword,
  onDelete,
}: {
  users: AdminUser[];
  onCreate: () => void;
  onEdit: (user: AdminUser) => void;
  onPassword: (user: AdminUser) => void;
  onDelete: (user: AdminUser) => void;
}) {
  const { t } = useI18n();
  return (
    <div className="mt-4 flex flex-col gap-4">
      <div className="flex justify-end">
        <button
          type="button"
          onClick={onCreate}
          className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white"
        >
          {t("settings.addUser")}
        </button>
      </div>
      <div className="flex flex-col gap-3 md:hidden">
        {users.map((user) => (
          <article key={user.id} className="rounded-xl border border-line p-3">
            <p className="font-semibold text-ink">{user.displayName}</p>
            <p className="text-xs text-muted">@{user.username}</p>
            <div className="mt-2 flex flex-wrap gap-1">
              <Pill>{user.role === "admin" ? t("auth.roleAdmin") : t("auth.roleMember")}</Pill>
              {user.authMode !== "local" ? <Pill>{t("settings.badgeSso")}</Pill> : null}
              {user.authMode !== "oidc" ? <Pill>{t("settings.badgePassword")}</Pill> : null}
              {user.isBreakGlass ? <Pill>{t("settings.breakGlass")}</Pill> : null}
              <Pill>{user.isActive ? t("settings.active") : t("settings.inactive")}</Pill>
            </div>
            <div className="mt-3 flex flex-wrap gap-3">
              <button type="button" className="text-sm font-semibold text-pine" onClick={() => onEdit(user)}>
                {t("settings.edit")}
              </button>
              <button type="button" className="text-sm font-semibold text-pine" onClick={() => onPassword(user)}>
                {t("settings.password")}
              </button>
              <button type="button" className="text-sm font-semibold text-clay" onClick={() => onDelete(user)}>
                {t("settings.delete")}
              </button>
            </div>
          </article>
        ))}
      </div>
      <div className="hidden overflow-x-auto md:block">
        <table className="min-w-full text-left text-sm">
          <thead className="text-xs uppercase tracking-[0.12em] text-muted">
            <tr>
              <th className="px-2 py-2">{t("settings.displayName")}</th>
              <th className="px-2 py-2">{t("settings.role")}</th>
              <th className="px-2 py-2">{t("settings.login")}</th>
              <th className="px-2 py-2">{t("settings.status")}</th>
              <th className="px-2 py-2">{t("settings.actions")}</th>
            </tr>
          </thead>
          <tbody>
            {users.map((user) => (
              <tr key={user.id} className="border-t border-line">
                <td className="px-2 py-3">
                  <p className="font-semibold text-ink">{user.displayName}</p>
                  <p className="text-xs text-muted">@{user.username}</p>
                </td>
                <td className="px-2 py-3">
                  <Pill>{user.role === "admin" ? t("auth.roleAdmin") : t("auth.roleMember")}</Pill>
                </td>
                <td className="px-2 py-3">
                  <div className="flex flex-wrap gap-1">
                    {user.authMode !== "local" ? <Pill>{t("settings.badgeSso")}</Pill> : null}
                    {user.authMode !== "oidc" ? <Pill>{t("settings.badgePassword")}</Pill> : null}
                    {user.isBreakGlass ? <Pill>{t("settings.breakGlass")}</Pill> : null}
                  </div>
                </td>
                <td className="px-2 py-3">
                  <Pill>{user.isActive ? t("settings.active") : t("settings.inactive")}</Pill>
                </td>
                <td className="px-2 py-3">
                  <div className="flex flex-wrap gap-2">
                    <button type="button" className="text-sm font-semibold text-pine" onClick={() => onEdit(user)}>
                      {t("settings.edit")}
                    </button>
                    <button type="button" className="text-sm font-semibold text-pine" onClick={() => onPassword(user)}>
                      {t("settings.password")}
                    </button>
                    <button type="button" className="text-sm font-semibold text-clay" onClick={() => onDelete(user)}>
                      {t("settings.delete")}
                    </button>
                  </div>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function SsoPanel({
  settings,
  onSave,
}: {
  settings: AdminSettings;
  onSave: (next: AdminSettingsWritable) => void;
}) {
  const { t } = useI18n();
  const [enabled, setEnabled] = useState(settings.oidcEnabled);
  const [provider, setProvider] = useState(settings.oidcProviderName);
  const adminGroups = settings.oidcAdminGroups ?? [];
  const memberGroups = settings.oidcMemberGroups ?? [];
  return (
    <form
      className="mt-4 flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        onSave({
          oidcEnabled: enabled,
          oidcProviderName: provider,
          refreshIntervalHours: settings.refreshIntervalHours,
          snapshotEnabled: settings.snapshotEnabled,
          snapshotTime: settings.snapshotTime,
          snapshotTz: settings.snapshotTz,
        });
      }}
    >
      <dl className="grid gap-2 text-sm">
        <div>
          <dt className="text-xs uppercase tracking-[0.12em] text-muted">{t("settings.issuer")}</dt>
          <dd>{settings.issuerUrl ?? "—"}</dd>
        </div>
        <div>
          <dt className="text-xs uppercase tracking-[0.12em] text-muted">{t("settings.clientId")}</dt>
          <dd>{settings.clientId ?? "—"}</dd>
        </div>
        <div>
          <dt className="text-xs uppercase tracking-[0.12em] text-muted">{t("settings.configStatus")}</dt>
          <dd>{settings.oidcConfigured ? t("settings.configured") : t("settings.notConfigured")}</dd>
        </div>
        <div>
          <dt className="text-xs uppercase tracking-[0.12em] text-muted">{t("settings.accessMode")}</dt>
          <dd>{settings.oidcGroupMapping ? t("settings.accessModeGroups") : t("settings.accessModeAllowlist")}</dd>
        </div>
        <div>
          <dt className="text-xs uppercase tracking-[0.12em] text-muted">{t("settings.adminGroups")}</dt>
          <dd>{adminGroups.length > 0 ? adminGroups.join(", ") : t("settings.notSet")}</dd>
        </div>
        <div>
          <dt className="text-xs uppercase tracking-[0.12em] text-muted">{t("settings.memberGroups")}</dt>
          <dd>{memberGroups.length > 0 ? memberGroups.join(", ") : t("settings.notSet")}</dd>
        </div>
      </dl>
      <p className="text-sm text-muted">{t("settings.groupMappingHint")}</p>
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={enabled} onChange={(event) => setEnabled(event.target.checked)} />
        {t("settings.enableSso")}
      </label>
      <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="oidc-provider">
        {t("settings.providerName")}
      </label>
      <input
        id="oidc-provider"
        value={provider}
        placeholder={t("settings.providerHint")}
        onChange={(event) => setProvider(event.target.value)}
        className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
      />
      <button type="submit" className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white">
        {t("settings.save")}
      </button>
    </form>
  );
}

function VaultPanel({
  vaultUnlocked,
  initialOpenBao,
  onChangePassword,
  onBackup,
  onToast,
  onError,
}: {
  vaultUnlocked: boolean;
  initialOpenBao?: AdminOpenBao;
  onChangePassword?: () => void;
  onBackup: () => void;
  onToast: (message: string) => void;
  onError: (message: string) => void;
}) {
  const { t } = useI18n();
  const [openbao, setOpenBao] = useState<AdminOpenBao | null>(initialOpenBao ?? null);
  const [address, setAddress] = useState(initialOpenBao?.address ?? "");
  const [mount, setMount] = useState(initialOpenBao?.mount || "secret");
  const [secretPath, setSecretPath] = useState(initialOpenBao?.secretPath || "kinworth/vault-key");
  const [authMode, setAuthMode] = useState<"approle" | "token">(initialOpenBao?.authMode ?? "approle");
  const [roleId, setRoleId] = useState(initialOpenBao?.roleId ?? "");
  const [secretId, setSecretId] = useState("");
  const [token, setToken] = useState("");
  const [banner, setBanner] = useState<string | null>(null);
  const [bannerOk, setBannerOk] = useState(false);
  const [switchLocalOpen, setSwitchLocalOpen] = useState(false);
  const [localPassword, setLocalPassword] = useState("");
  const [localPasswordConfirm, setLocalPasswordConfirm] = useState("");
  const [recoveryKey, setRecoveryKey] = useState<string | null>(null);

  useEffect(() => {
    if (initialOpenBao) {
      return;
    }
    let cancelled = false;
    loadAdminOpenBao()
      .then((next) => {
        if (cancelled) {
          return;
        }
        applyOpenBao(next);
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          onError(readFailure(err).detail);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [initialOpenBao]);

  function applyOpenBao(next: AdminOpenBao) {
    setOpenBao(next);
    setAddress(next.address);
    setMount(next.mount || "secret");
    setSecretPath(next.secretPath || "kinworth/vault-key");
    setAuthMode(next.authMode);
    setRoleId(next.roleId ?? "");
    setSecretId("");
    setToken("");
  }

  function formInput(): AdminOpenBaoInput {
    return {
      address,
      mount,
      secretPath,
      authMode,
      roleId: roleId || undefined,
      secretId: secretId || undefined,
      token: token || undefined,
    };
  }

  const kmsActive = openbao?.enabled === true || openbao?.vaultKeyMode === "openbao_kms";
  const status = openbao?.status ?? "unconfigured";
  const statusLabel =
    status === "connected" && openbao?.enabled
      ? t("settings.openbaoConnected")
      : status === "sealed"
        ? t("settings.openbaoSealed")
        : status === "unreachable"
          ? t("settings.openbaoUnreachable")
          : t("settings.openbaoUnconfigured");
  const statusClass =
    status === "connected" && openbao?.enabled
      ? "bg-pine-soft text-pine"
      : status === "sealed"
        ? "bg-sand text-ink"
        : status === "unreachable"
          ? "bg-clay-soft text-clay"
          : "bg-sand text-muted";

  return (
    <div className="mt-4 flex flex-col gap-4">
      <div className="rounded-xl bg-pine-soft px-3 py-3 text-sm text-pine">
        {vaultUnlocked ? t("settings.vaultStatus") : t("auth.unlockHint")}
      </div>
      <div className="rounded-xl border border-line px-3 py-3">
        <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("settings.vaultModeLabel")}</p>
        <p className="mt-1 font-serif text-lg text-ink">
          {kmsActive ? t("settings.vaultModeKms") : t("settings.vaultModeLocal")}
        </p>
        <p className="mt-1 text-sm text-muted">
          {kmsActive ? t("settings.vaultModeKmsHint") : t("settings.vaultModeLocalHint")}
        </p>
        {!kmsActive && onChangePassword ? (
          <button
            type="button"
            onClick={onChangePassword}
            className="mt-3 min-h-11 rounded-xl border border-line bg-card px-3 py-2 text-sm font-semibold"
          >
            {t("header.changePassword")}
          </button>
        ) : null}
      </div>
      <button
        type="button"
        onClick={onBackup}
        className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white"
      >
        {t("settings.downloadBackup")}
      </button>
      <p className="-mt-2 text-xs text-muted">{t(kmsActive ? "settings.backupHintKms" : "settings.backupHint")}</p>
      {recoveryKey ? (
        <p className="rounded-xl bg-sand px-3 py-2 font-mono text-sm text-ink">{recoveryKey}</p>
      ) : null}
      <section className="rounded-xl border border-line p-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="font-serif text-lg text-ink">{t("settings.openbaoTitle")}</h2>
          <span className={`rounded-full px-2 py-1 text-xs font-semibold ${statusClass}`}>{statusLabel}</span>
        </div>
        <form
          className="mt-3 flex flex-col gap-3"
          onSubmit={(event) => {
            event.preventDefault();
          }}
        >
          <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="openbao-address">
            {t("settings.openbaoAddress")}
          </label>
          <input
            id="openbao-address"
            value={address}
            placeholder={t("settings.openbaoAddressHint")}
            onChange={(event) => setAddress(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
          />
          <div className="grid gap-3 md:grid-cols-2">
            <div className="flex flex-col gap-2">
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="openbao-mount">
                {t("settings.openbaoMount")}
              </label>
              <input
                id="openbao-mount"
                value={mount}
                onChange={(event) => setMount(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
            </div>
            <div className="flex flex-col gap-2">
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="openbao-path">
                {t("settings.openbaoSecretPath")}
              </label>
              <input
                id="openbao-path"
                value={secretPath}
                onChange={(event) => setSecretPath(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
            </div>
          </div>
          <p className="text-xs font-semibold uppercase tracking-[0.14em] text-muted">{t("settings.openbaoAuth")}</p>
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              aria-pressed={authMode === "approle"}
              onClick={() => setAuthMode("approle")}
              className={`min-h-11 rounded-xl px-3 py-2 text-sm font-semibold ${
                authMode === "approle" ? "bg-pine-soft text-pine" : "bg-sand text-ink"
              }`}
            >
              {t("settings.openbaoApprole")}
            </button>
            <button
              type="button"
              aria-pressed={authMode === "token"}
              onClick={() => setAuthMode("token")}
              className={`min-h-11 rounded-xl px-3 py-2 text-sm font-semibold ${
                authMode === "token" ? "bg-pine-soft text-pine" : "bg-sand text-ink"
              }`}
            >
              {t("settings.openbaoTokenMode")}
            </button>
          </div>
          {authMode === "approle" ? (
            <>
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="openbao-role">
                {t("settings.openbaoRoleId")}
              </label>
              <input
                id="openbao-role"
                value={roleId}
                onChange={(event) => setRoleId(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="openbao-secret">
                {t("settings.openbaoSecretId")}
              </label>
              <input
                id="openbao-secret"
                type="password"
                autoComplete="off"
                value={secretId}
                placeholder={openbao?.hasSecret ? t("settings.openbaoSecretKept") : undefined}
                onChange={(event) => setSecretId(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
            </>
          ) : (
            <>
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="openbao-token">
                {t("settings.openbaoToken")}
              </label>
              <input
                id="openbao-token"
                type="password"
                autoComplete="off"
                value={token}
                placeholder={openbao?.hasSecret ? t("settings.openbaoSecretKept") : undefined}
                onChange={(event) => setToken(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
            </>
          )}
          {banner ? (
            <p role="status" className={`rounded-xl px-3 py-2 text-sm ${bannerOk ? "bg-pine-soft text-pine" : "bg-clay-soft text-clay"}`}>
              {banner}
            </p>
          ) : null}
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              onClick={async () => {
                try {
                  const result = await testAdminOpenBao(formInput());
                  setBannerOk(result.ok);
                  setBanner(result.ok ? t("settings.openbaoTestOk") : t("settings.openbaoTestFailed"));
                } catch (err) {
                  setBannerOk(false);
                  setBanner(t("settings.openbaoTestFailed"));
                  onError(readFailure(err).detail);
                }
              }}
              className="min-h-11 rounded-xl bg-sand px-3 py-2 text-sm font-semibold text-ink"
            >
              {t("settings.openbaoTest")}
            </button>
            {!kmsActive ? (
              <button
                type="button"
                disabled={!vaultUnlocked}
                onClick={async () => {
                  if (!vaultUnlocked) {
                    onError(t("settings.openbaoNeedVault"));
                    return;
                  }
                  if (!window.confirm(t("settings.vaultConfirmKms"))) {
                    return;
                  }
                  try {
                    const saved = await enableAdminOpenBao(formInput());
                    applyOpenBao(saved);
                    setBannerOk(true);
                    setBanner(t("settings.openbaoEnabled"));
                    onToast(t("settings.openbaoEnabled"));
                  } catch (err) {
                    onError(readFailure(err).detail);
                  }
                }}
                className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
              >
                {t("settings.vaultSwitchToKms")}
              </button>
            ) : (
              <button
                type="button"
                onClick={() => setSwitchLocalOpen(true)}
                className="min-h-11 rounded-xl px-3 py-2 text-sm font-semibold text-clay"
              >
                {t("settings.vaultSwitchToLocal")}
              </button>
            )}
          </div>
        </form>
        {switchLocalOpen ? (
          <form
            className="mt-3 flex flex-col gap-3 rounded-xl bg-sand/50 p-3"
            onSubmit={async (event) => {
              event.preventDefault();
              if (!window.confirm(t("settings.vaultConfirmLocal"))) {
                return;
              }
              if (localPassword !== localPasswordConfirm) {
                onError(t("auth.passwordMismatch"));
                return;
              }
              try {
                const saved = await disableAdminOpenBao(true, localPassword, localPasswordConfirm);
                applyOpenBao(saved);
                setRecoveryKey(saved.recoveryKey ?? null);
                setSwitchLocalOpen(false);
                setLocalPassword("");
                setLocalPasswordConfirm("");
                setBannerOk(true);
                setBanner(t("settings.openbaoDisabled"));
                onToast(t("settings.openbaoDisabled"));
              } catch (err) {
                onError(readFailure(err).detail);
              }
            }}
          >
            <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="local-vault-password">
              {t("settings.vaultNewPassword")}
            </label>
            <input
              id="local-vault-password"
              type="password"
              autoComplete="new-password"
              value={localPassword}
              onChange={(event) => setLocalPassword(event.target.value)}
              className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
            />
            <input
              id="local-vault-password-confirm"
              type="password"
              autoComplete="new-password"
              value={localPasswordConfirm}
              onChange={(event) => setLocalPasswordConfirm(event.target.value)}
              className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
            />
            <button type="submit" className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white">
              {t("settings.vaultSwitchConfirm")}
            </button>
          </form>
        ) : null}
        <p className="mt-3 text-sm text-muted">{kmsActive ? t("settings.openbaoBreakGlass") : t("settings.vaultModeLocalHint")}</p>
      </section>
    </div>
  );
}

function AutomationPanel({
  settings,
  onSave,
  onInvalid,
}: {
  settings: AdminSettings;
  onSave: (next: AdminSettingsWritable) => void;
  onInvalid: (message: string) => void;
}) {
  const { t } = useI18n();
  const [hours, setHours] = useState(String(settings.refreshIntervalHours));
  const [enabled, setEnabled] = useState(settings.snapshotEnabled);
  const [time, setTime] = useState(settings.snapshotTime);
  const [tz, setTz] = useState(settings.snapshotTz);
  return (
    <form
      className="mt-4 flex flex-col gap-3"
      onSubmit={(event) => {
        event.preventDefault();
        const parsed = Number(hours);
        if (!Number.isInteger(parsed) || parsed < 0 || parsed > 168) {
          onInvalid(t("settings.invalidHours"));
          return;
        }
        if (!/^\d{2}:\d{2}$/.test(time)) {
          onInvalid(t("settings.invalidTime"));
          return;
        }
        onSave({
          oidcEnabled: settings.oidcEnabled,
          oidcProviderName: settings.oidcProviderName,
          refreshIntervalHours: parsed,
          snapshotEnabled: enabled,
          snapshotTime: time,
          snapshotTz: tz,
        });
      }}
    >
      <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="refresh-hours">
        {t("settings.refreshHours")}
      </label>
      <input
        id="refresh-hours"
        inputMode="numeric"
        value={hours}
        onChange={(event) => setHours(event.target.value)}
        className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
      />
      <label className="flex items-center gap-2 text-sm">
        <input type="checkbox" checked={enabled} onChange={(event) => setEnabled(event.target.checked)} />
        {t("settings.dailySnapshot")}
      </label>
      <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="snapshot-time">
        {t("settings.snapshotTime")}
      </label>
      <input
        id="snapshot-time"
        value={time}
        onChange={(event) => setTime(event.target.value)}
        className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
      />
      <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="snapshot-tz">
        {t("settings.timezone")}
      </label>
      <input
        id="snapshot-tz"
        value={tz}
        onChange={(event) => setTz(event.target.value)}
        className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
      />
      <button type="submit" className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white">
        {t("settings.save")}
      </button>
    </form>
  );
}

function UserModal({
  user,
  onClose,
  onSave,
}: {
  user: AdminUser | null;
  onClose: () => void;
  onSave: (input: AdminUserInput) => void;
}) {
  const { t } = useI18n();
  const [username, setUsername] = useState(user?.username ?? "");
  const [displayName, setDisplayName] = useState(user?.displayName ?? "");
  const [role, setRole] = useState<AdminUser["role"]>(user?.role ?? "member");
  const [authMode, setAuthMode] = useState<AdminUser["authMode"]>(user?.authMode ?? "local");
  const [password, setPassword] = useState("");
  const [oidcSubject, setOidcSubject] = useState(user?.oidcSubject ?? "");
  const [oidcEmail, setOidcEmail] = useState(user?.oidcEmail ?? "");
  const needsPassword = !user && (authMode === "local" || authMode === "both");
  const needsOidc = authMode === "oidc" || authMode === "both";
  const title = user ? t("settings.editTitle") : t("settings.createTitle");
  const canSave = useMemo(() => {
    if (!username.trim() || !displayName.trim()) {
      return false;
    }
    if (needsPassword && password.length < 10) {
      return false;
    }
    if (needsOidc && !oidcSubject.trim() && !oidcEmail.trim()) {
      return false;
    }
    return true;
  }, [displayName, needsOidc, needsPassword, oidcEmail, oidcSubject, password.length, username]);

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-scrim p-4">
      <form
        className="w-full max-w-md rounded-2xl border border-line bg-card p-5 shadow-sm"
        onSubmit={(event) => {
          event.preventDefault();
          onSave({
            username,
            displayName,
            role,
            authMode,
            password: password || undefined,
            // The server keeps a field that is missing, so an emptied one is sent as "".
            oidcSubject: oidcSubject.trim() || (user ? "" : undefined),
            oidcEmail: oidcEmail.trim() || (user ? "" : undefined),
          });
        }}
      >
        <h2 className="font-serif text-xl text-ink">{title}</h2>
        <div className="mt-4 flex flex-col gap-3">
          {!user ? (
            <>
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="new-username">
                {t("settings.username")}
              </label>
              <input
                id="new-username"
                type="text"
                autoComplete="username"
                value={username}
                onChange={(event) => setUsername(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
            </>
          ) : null}
          <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="new-display">
            {t("settings.displayName")}
          </label>
          <input
            id="new-display"
            type="text"
            value={displayName}
            onChange={(event) => setDisplayName(event.target.value)}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
          />
          <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="new-role">
            {t("settings.role")}
          </label>
          <select
            id="new-role"
            value={role}
            onChange={(event) => setRole(event.target.value as AdminUser["role"])}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
          >
            <option value="admin">{t("auth.roleAdmin")}</option>
            <option value="member">{t("auth.roleMember")}</option>
          </select>
          <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="new-auth">
            {t("settings.login")}
          </label>
          <select
            id="new-auth"
            value={authMode}
            onChange={(event) => setAuthMode(event.target.value as AdminUser["authMode"])}
            className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
          >
            <option value="local">{t("settings.authLocal")}</option>
            <option value="oidc">{t("settings.authOidc")}</option>
            <option value="both">{t("settings.authBoth")}</option>
          </select>
          {needsPassword ? (
            <>
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="new-password">
                {t("settings.password")}
              </label>
              <input
                id="new-password"
                type="password"
                value={password}
                onChange={(event) => setPassword(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
            </>
          ) : null}
          {needsOidc ? (
            <>
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="new-subject">
                {t("settings.oidcSubject")}
              </label>
              <input
                id="new-subject"
                type="text"
                value={oidcSubject}
                onChange={(event) => setOidcSubject(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
              <label className="text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="new-email">
                {t("settings.oidcEmail")}
              </label>
              <input
                id="new-email"
                type="email"
                value={oidcEmail}
                onChange={(event) => setOidcEmail(event.target.value)}
                className="min-h-11 rounded-xl border border-line bg-paper px-3 py-2 text-sm"
              />
            </>
          ) : null}
        </div>
        <div className="mt-5 flex justify-end gap-2">
          <button type="button" onClick={onClose} className="min-h-11 rounded-xl px-3 py-2 text-sm font-semibold text-muted">
            {t("settings.cancel")}
          </button>
          <button
            type="submit"
            disabled={!canSave}
            className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
          >
            {t("settings.save")}
          </button>
        </div>
      </form>
    </div>
  );
}

function PasswordModal({
  user,
  onClose,
  onSave,
}: {
  user: AdminUser;
  onClose: () => void;
  onSave: (password: string) => void;
}) {
  const { t } = useI18n();
  const [password, setPassword] = useState("");
  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-scrim p-4">
      <form
        className="w-full max-w-md rounded-2xl border border-line bg-card p-5 shadow-sm"
        onSubmit={(event) => {
          event.preventDefault();
          onSave(password);
        }}
      >
        <h2 className="font-serif text-xl text-ink">{t("settings.passwordTitle")}</h2>
        <p className="mt-1 text-sm text-muted">@{user.username}</p>
        <label className="mt-4 block text-xs font-semibold uppercase tracking-[0.14em] text-muted" htmlFor="reset-password">
          {t("settings.password")}
        </label>
        <input
          id="reset-password"
          type="password"
          autoComplete="new-password"
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          className="mt-2 min-h-11 w-full rounded-xl border border-line bg-paper px-3 py-2 text-sm"
        />
        <div className="mt-5 flex justify-end gap-2">
          <button type="button" onClick={onClose} className="min-h-11 rounded-xl px-3 py-2 text-sm font-semibold text-muted">
            {t("settings.cancel")}
          </button>
          <button
            type="submit"
            disabled={password.length < 10}
            className="min-h-11 rounded-xl bg-pine-fill px-3 py-2 text-sm font-semibold text-white disabled:opacity-60"
          >
            {t("settings.save")}
          </button>
        </div>
      </form>
    </div>
  );
}

function Pill({ children }: { children: string }) {
  return <span className="rounded-full bg-sand px-2 py-1 text-xs font-semibold text-ink">{children}</span>;
}
