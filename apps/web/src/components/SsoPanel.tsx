import { useState, type ReactNode } from "react";

import {
  readFailure,
  removeAdminSso,
  saveAdminSettings,
  saveAdminSso,
  testAdminSso,
  type AdminSettings,
  type AdminSsoProvider,
} from "../api";
import { useI18n } from "../i18n";

const LABEL = "text-xs font-semibold uppercase tracking-[0.14em] text-muted";
const INPUT = "min-h-11 w-full rounded-xl border border-line bg-paper px-3 py-2 text-sm";
const SECONDARY = "min-h-11 rounded-xl bg-sand px-3 py-2 text-sm font-semibold text-ink disabled:opacity-60";

const FAILURES = {
  oidc_issuer_invalid: "settings.ssoIssuerInvalid",
  oidc_internal_issuer_invalid: "settings.ssoInternalIssuerInvalid",
  oidc_client_id_missing: "settings.ssoClientIdMissing",
  oidc_secret_missing: "settings.ssoSecretMissing",
  oidc_access_missing: "settings.ssoAccessMissing",
  oidc_env_managed: "settings.ssoFromEnvironment",
  admin_lockout: "settings.adminLockout",
  admin_groups_lockout: "settings.ssoAdminGroupsLockout",
} as const;

const TEST_RESULTS = {
  ok: "settings.ssoTestOk",
  credentials_unchecked: "settings.ssoTestUnchecked",
  credentials_rejected: "settings.ssoTestRejected",
  provider_unusable: "settings.ssoTestUnusable",
} as const;

const listText = (values: string[]) => values.join(", ");
const listOf = (text: string) =>
  text
    .split(",")
    .map((value) => value.trim())
    .filter(Boolean);

export function SsoPanel({
  settings,
  onSaved,
}: {
  settings: AdminSettings;
  onSaved: (settings: AdminSettings) => void;
}) {
  const { t } = useI18n();
  const fromEnvironment = settings.oidcSource === "environment";
  const [enabled, setEnabled] = useState(settings.oidcEnabled || !settings.oidcConfigured);
  const [providerName, setProviderName] = useState(settings.oidcProviderName);
  const [issuer, setIssuer] = useState(settings.issuerUrl ?? "");
  const [internalIssuer, setInternalIssuer] = useState(settings.internalIssuerUrl ?? "");
  const [clientId, setClientId] = useState(settings.clientId ?? "");
  const [clientSecret, setClientSecret] = useState("");
  const [adminGroups, setAdminGroups] = useState(listText(settings.oidcAdminGroups));
  const [memberGroups, setMemberGroups] = useState(listText(settings.oidcMemberGroups));
  const [viewerGroups, setViewerGroups] = useState(listText(settings.oidcViewerGroups));
  const [allowedEmails, setAllowedEmails] = useState(listText(settings.oidcAllowedEmails));
  // Fixed at the start, so the section does not close while someone empties a field.
  const [moreOpen] = useState(Boolean(internalIssuer || allowedEmails));
  const [result, setResult] = useState<{ ok: boolean; text: string; detail?: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const provider = (): AdminSsoProvider => ({
    issuerUrl: issuer,
    internalIssuerUrl: internalIssuer,
    clientId,
    clientSecret,
    adminGroups: listOf(adminGroups),
    memberGroups: listOf(memberGroups),
    viewerGroups: listOf(viewerGroups),
    allowedEmails: listOf(allowedEmails),
  });

  async function run(action: () => unknown) {
    setBusy(true);
    setResult(null);
    try {
      await action();
    } catch (err) {
      const failure = readFailure(err);
      const known = FAILURES[failure.code as keyof typeof FAILURES];
      setResult({ ok: false, text: known ? t(known) : failure.detail || t("settings.ssoFailed") });
    } finally {
      setBusy(false);
    }
  }

  const save = () =>
    run(async () => {
      const saved = fromEnvironment
        ? await saveAdminSettings({
            oidcEnabled: enabled,
            oidcProviderName: providerName,
            refreshIntervalHours: settings.refreshIntervalHours,
            snapshotEnabled: settings.snapshotEnabled,
            snapshotTime: settings.snapshotTime,
            snapshotTz: settings.snapshotTz,
          })
        : await saveAdminSso({ enabled, providerName, ...provider() });
      setClientSecret("");
      onSaved(saved);
      setResult({ ok: true, text: t("settings.saved") });
    });

  const test = () =>
    run(async () => {
      const answer = await testAdminSso(provider());
      setResult({ ok: answer.ok, text: t(TEST_RESULTS[answer.status]), detail: answer.detail });
    });

  const remove = () => {
    if (!window.confirm(t("settings.ssoConfirmRemove"))) {
      return;
    }
    void run(async () => {
      const saved = await removeAdminSso();
      setEnabled(true);
      setProviderName(saved.oidcProviderName);
      for (const clear of [
        setIssuer,
        setInternalIssuer,
        setClientId,
        setClientSecret,
        setAdminGroups,
        setMemberGroups,
        setViewerGroups,
        setAllowedEmails,
      ]) {
        clear("");
      }
      onSaved(saved);
      setResult({ ok: true, text: t("settings.ssoRemoved") });
    });
  };

  return (
    <form
      className="mt-4 flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      {settings.oidcCallbackUrl ? <CallbackAddress url={settings.oidcCallbackUrl} /> : null}

      {fromEnvironment ? (
        <EnvironmentProvider settings={settings} />
      ) : (
        <>
          <Field id="sso-issuer" label={t("settings.issuer")}>
            <input
              id="sso-issuer"
              type="url"
              value={issuer}
              placeholder={t("settings.ssoIssuerExample")}
              onChange={(event) => setIssuer(event.target.value)}
              className={INPUT}
            />
          </Field>
          <div className="grid gap-4 md:grid-cols-2">
            <Field id="sso-client-id" label={t("settings.clientId")}>
              <input
                id="sso-client-id"
                autoComplete="off"
                value={clientId}
                onChange={(event) => setClientId(event.target.value)}
                className={INPUT}
              />
            </Field>
            <Field id="sso-client-secret" label={t("settings.clientSecret")}>
              <input
                id="sso-client-secret"
                type="password"
                autoComplete="new-password"
                value={clientSecret}
                placeholder={settings.oidcConfigured ? t("settings.openbaoSecretKept") : ""}
                onChange={(event) => setClientSecret(event.target.value)}
                className={INPUT}
              />
            </Field>
            <Field id="sso-admin-groups" label={t("settings.adminGroups")}>
              <input
                id="sso-admin-groups"
                value={adminGroups}
                placeholder={t("settings.ssoAdminGroupsExample")}
                onChange={(event) => setAdminGroups(event.target.value)}
                className={INPUT}
              />
            </Field>
            <Field id="sso-member-groups" label={t("settings.memberGroups")}>
              <input
                id="sso-member-groups"
                value={memberGroups}
                placeholder={t("settings.ssoMemberGroupsExample")}
                onChange={(event) => setMemberGroups(event.target.value)}
                className={INPUT}
              />
            </Field>
            <Field id="sso-viewer-groups" label={t("settings.viewerGroups")}>
              <input
                id="sso-viewer-groups"
                value={viewerGroups}
                placeholder={t("settings.ssoViewerGroupsExample")}
                onChange={(event) => setViewerGroups(event.target.value)}
                className={INPUT}
              />
            </Field>
          </div>
          <p className="text-sm text-muted">{t("settings.ssoGroupsHint")}</p>
          <details open={moreOpen || undefined}>
            <summary className="min-h-11 cursor-pointer py-2 text-sm font-semibold text-ink">
              {t("settings.ssoMore")}
            </summary>
            <div className="mt-2 flex flex-col gap-4">
              <Field id="sso-allowed-emails" label={t("settings.ssoAllowedEmails")} hint={t("settings.ssoAllowedEmailsHint")}>
                <input
                  id="sso-allowed-emails"
                  value={allowedEmails}
                  placeholder={t("settings.ssoEmailExample")}
                  onChange={(event) => setAllowedEmails(event.target.value)}
                  className={INPUT}
                />
              </Field>
              <Field id="sso-internal-issuer" label={t("settings.ssoInternalIssuer")} hint={t("settings.ssoInternalIssuerHint")}>
                <input
                  id="sso-internal-issuer"
                  type="url"
                  value={internalIssuer}
                  placeholder={t("settings.ssoInternalIssuerExample")}
                  onChange={(event) => setInternalIssuer(event.target.value)}
                  className={INPUT}
                />
              </Field>
            </div>
          </details>
        </>
      )}

      <Field id="oidc-provider" label={t("settings.providerName")}>
        <input
          id="oidc-provider"
          value={providerName}
          maxLength={40}
          placeholder={t("settings.providerHint")}
          onChange={(event) => setProviderName(event.target.value)}
          className={INPUT}
        />
      </Field>
      <label className="flex min-h-11 items-center gap-2 text-sm">
        <input type="checkbox" checked={enabled} onChange={(event) => setEnabled(event.target.checked)} />
        {t("settings.enableSso")}
      </label>

      {result ? (
        <div
          role={result.ok ? "status" : "alert"}
          className={`rounded-xl px-3 py-2 text-sm ${result.ok ? "bg-pine-soft text-pine" : "bg-clay-soft text-clay"}`}
        >
          <p>{result.text}</p>
          {result.detail ? <p className="mt-1 break-words text-xs">{result.detail}</p> : null}
        </div>
      ) : null}

      <div className="flex flex-wrap gap-2">
        <button
          type="submit"
          disabled={busy}
          className="min-h-11 rounded-xl bg-pine-fill px-4 py-2 text-sm font-semibold text-white disabled:opacity-60"
        >
          {t("settings.save")}
        </button>
        <button
          type="button"
          disabled={busy}
          onClick={() => void test()}
          className={SECONDARY}
        >
          {t("settings.openbaoTest")}
        </button>
        {settings.oidcSource === "settings" ? (
          <button
            type="button"
            disabled={busy}
            onClick={remove}
            className="min-h-11 rounded-xl px-3 py-2 text-sm font-semibold text-clay disabled:opacity-60"
          >
            {t("settings.ssoRemove")}
          </button>
        ) : null}
      </div>
    </form>
  );
}

function Field({ id, label, hint, children }: { id: string; label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="flex min-w-0 flex-col gap-2">
      <label className={LABEL} htmlFor={id}>
        {label}
      </label>
      {children}
      {hint ? <p className="text-xs text-muted">{hint}</p> : null}
    </div>
  );
}

function CallbackAddress({ url }: { url: string }) {
  const { t } = useI18n();
  const [copied, setCopied] = useState(false);

  async function copy() {
    try {
      await navigator.clipboard.writeText(url);
      setCopied(true);
    } catch {
      // Without HTTPS the browser has no clipboard. The address can be selected.
      setCopied(false);
    }
  }

  return (
    <div className="rounded-xl border border-line p-3">
      <p className={LABEL}>{t("settings.ssoCallback")}</p>
      <div className="mt-2 flex flex-wrap items-center gap-2">
        <code className="min-w-0 flex-1 select-all break-all text-sm text-ink">{url}</code>
        <button type="button" onClick={() => void copy()} className={SECONDARY}>
          {copied ? t("auth.recoveryCopied") : t("auth.recoveryCopy")}
        </button>
      </div>
      <p className="mt-2 text-xs text-muted">{t("settings.ssoCallbackHint")}</p>
    </div>
  );
}

function EnvironmentProvider({ settings }: { settings: AdminSettings }) {
  const { t } = useI18n();
  const rows: [string, string | null][] = [
    [t("settings.issuer"), settings.issuerUrl],
    [t("settings.clientId"), settings.clientId],
    [t("settings.adminGroups"), listText(settings.oidcAdminGroups)],
    [t("settings.memberGroups"), listText(settings.oidcMemberGroups)],
    [t("settings.viewerGroups"), listText(settings.oidcViewerGroups)],
    [t("settings.accessMode"), settings.oidcGroupMapping ? t("settings.accessModeGroups") : t("settings.accessModeAllowlist")],
  ];
  return (
    <>
      <p className="rounded-xl bg-sand px-3 py-2 text-sm text-ink">{t("settings.ssoFromEnvironment")}</p>
      <dl className="grid gap-2 text-sm">
        {rows.map(([label, value]) => (
          <div key={label}>
            <dt className="text-xs uppercase tracking-[0.12em] text-muted">{label}</dt>
            <dd className="break-words">{value || t("settings.notSet")}</dd>
          </div>
        ))}
      </dl>
    </>
  );
}
