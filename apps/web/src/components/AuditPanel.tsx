import { useEffect, useState } from "react";

import { loadAuditLog, type AuditEntry } from "../api";
import { useI18n } from "../i18n";
import { formatDateTime } from "../i18n/format";

const ACTIONS = {
  setup_completed: "audit.setupCompleted",
  sign_in: "audit.signIn",
  sign_in_blocked: "audit.signInBlocked",
  sign_out: "audit.signOut",
  ledger_unlocked: "audit.ledgerUnlocked",
  ledger_locked: "audit.ledgerLocked",
  password_changed: "audit.passwordChanged",
  password_reset: "audit.passwordReset",
  recovery_key_used: "audit.recoveryKeyUsed",
  user_created: "audit.userCreated",
  user_changed: "audit.userChanged",
  user_deleted: "audit.userDeleted",
  sso_session_ended: "audit.ssoSessionEnded",
  sso_provider_saved: "audit.ssoProviderSaved",
  sso_provider_removed: "audit.ssoProviderRemoved",
  settings_changed: "audit.settingsChanged",
  openbao_enabled: "audit.openbaoEnabled",
  openbao_disabled: "audit.openbaoDisabled",
  backup_created: "audit.backupCreated",
  backup_downloaded: "audit.backupDownloaded",
  data_exported: "audit.dataExported",
  statement_imported: "audit.statementImported",
  history_imported: "audit.historyImported",
  account_deleted: "audit.accountDeleted",
} as const;

/** What the server records for a person whose name it does not know. */
const UNKNOWN_ACTOR = "unknown";

export function AuditPanel() {
  const { t } = useI18n();
  const [entries, setEntries] = useState<AuditEntry[]>([]);
  const [nextBefore, setNextBefore] = useState<number | null>(null);
  const [state, setState] = useState<"loading" | "ready" | "failed">("loading");

  async function load(before?: number) {
    setState("loading");
    try {
      const page = await loadAuditLog(before);
      setEntries((known) => (before === undefined ? page.entries : [...known, ...page.entries]));
      setNextBefore(page.nextBefore);
      setState("ready");
    } catch {
      setState("failed");
    }
  }

  useEffect(() => {
    void load();
  }, []);

  return (
    <div className="mt-4 flex flex-col gap-3">
      <p className="text-sm text-muted">{t("audit.intro")}</p>
      {entries.length > 0 ? (
        <ul className="divide-y divide-line rounded-xl border border-line">
          {entries.map((entry) => (
            <AuditRow key={entry.id} entry={entry} />
          ))}
        </ul>
      ) : null}
      {state === "loading" ? <p className="text-sm text-muted">{t("audit.loading")}</p> : null}
      {state === "ready" && entries.length === 0 ? <p className="text-sm text-muted">{t("audit.empty")}</p> : null}
      {state === "failed" ? (
        <p role="alert" className="text-sm text-clay">
          {t("audit.failed")}
        </p>
      ) : null}
      {nextBefore !== null ? (
        <button
          type="button"
          disabled={state === "loading"}
          onClick={() => void load(nextBefore)}
          className="min-h-11 rounded-xl bg-sand px-3 py-2 text-sm font-semibold text-ink disabled:opacity-60"
        >
          {t("audit.more")}
        </button>
      ) : null}
    </div>
  );
}

function AuditRow({ entry }: { entry: AuditEntry }) {
  const { t, locale } = useI18n();
  const action = ACTIONS[entry.action as keyof typeof ACTIONS];
  const actor =
    entry.actor === null
      ? t("audit.server")
      : entry.actor === UNKNOWN_ACTOR && entry.actorId === null
        ? t("audit.unknown")
        : entry.actor;
  const address =
    entry.client && entry.forwardedFor
      ? t("audit.clientViaProxy", { address: entry.forwardedFor, proxy: entry.client })
      : entry.client
        ? t("audit.client", { address: entry.client })
        : null;
  return (
    <li className="px-3 py-2 text-sm">
      <div className="flex flex-wrap items-baseline justify-between gap-x-3">
        <p className="font-semibold text-ink">
          {action ? t(action) : entry.action}
          {entry.outcome === "failure" ? (
            <span className="ml-2 rounded-full bg-clay-soft px-2 py-0.5 text-xs text-clay">{t("audit.failure")}</span>
          ) : null}
        </p>
        <time dateTime={entry.at} className="text-xs text-muted">
          {formatDateTime(locale, entry.at)}
        </time>
      </div>
      <p className="break-words text-ink">
        {entry.target ? `${actor} → ${entry.target}` : actor}
        {address ? <span className="text-muted">{` ${address}`}</span> : null}
      </p>
      {entry.detail ? <p className="break-words font-mono text-xs text-muted">{entry.detail}</p> : null}
    </li>
  );
}
