import { useEffect, useState } from "react";

import {
  loadAdminNotifications,
  readFailure,
  saveAdminNotifications,
  testAdminNotifications,
  type AdminNotifications,
  type AdminNotificationsInput,
  type AdminReceiver,
} from "../api";
import { useI18n } from "../i18n";

const LABEL = "text-xs font-semibold uppercase tracking-[0.14em] text-muted";
const INPUT = "min-h-11 w-full rounded-xl border border-line bg-paper px-3 py-2 text-sm";

const FAILURES = {
  notification_address_invalid: "notifications.addressInvalid",
  notification_topic_missing: "notifications.topicMissing",
  notification_token_missing: "notifications.tokenMissing",
  notification_token_invalid: "notifications.tokenInvalid",
} as const;

const TEST_RESULTS = {
  sent: "notifications.testSent",
  rejected: "notifications.testRejected",
  unreachable: "notifications.testUnreachable",
} as const;

type Notice = { ok: boolean; text: string };
type PendingNotice = Promise<Notice>;

export function NotificationPanel() {
  const { t } = useI18n();
  const [stored, setStored] = useState<AdminNotifications | null>(null);
  const [enabled, setEnabled] = useState(false);
  const [kind, setKind] = useState<AdminReceiver["kind"]>("ntfy");
  const [address, setAddress] = useState("");
  const [token, setToken] = useState("");
  const [removeToken, setRemoveToken] = useState(false);
  const [notice, setNotice] = useState<Notice | null>(null);
  const [busy, setBusy] = useState(false);

  function show(next: AdminNotifications) {
    setStored(next);
    // Someone who opens this without a receiver wants to switch it on.
    setEnabled(next.enabled || !next.address);
    setKind(next.kind);
    setAddress(next.address);
    setToken("");
    setRemoveToken(false);
  }

  function fail(err: unknown) {
    const failure = readFailure(err);
    const known = FAILURES[failure.code as keyof typeof FAILURES];
    setNotice({ ok: false, text: known ? t(known) : failure.detail || t("notifications.failed") });
  }

  useEffect(() => {
    let cancelled = false;
    loadAdminNotifications()
      .then((next) => {
        if (!cancelled) {
          show(next);
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          fail(err);
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  function input(): AdminNotificationsInput {
    const receiver = { enabled, kind, address };
    if (removeToken) {
      return { ...receiver, token: "" };
    }
    return token ? { ...receiver, token } : receiver;
  }

  async function run(action: () => PendingNotice) {
    setBusy(true);
    setNotice(null);
    try {
      setNotice(await action());
    } catch (err) {
      fail(err);
    } finally {
      setBusy(false);
    }
  }

  const save = () =>
    run(async () => {
      show(await saveAdminNotifications(input()));
      return { ok: true, text: t("settings.saved") };
    });

  const test = () =>
    run(async () => {
      const answer = await testAdminNotifications(input());
      if (answer.ok && stored?.failing) {
        // Only the warning can be out of date. What is in the form stays.
        setStored(await loadAdminNotifications());
      }
      return { ok: answer.ok, text: t(TEST_RESULTS[answer.status], { status: String(answer.httpStatus ?? "") }) };
    });

  return (
    <form
      className="mt-4 flex flex-col gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <p className="text-sm text-muted">{t("notifications.intro")}</p>
      {stored?.enabled && stored.failing ? (
        <p role="alert" className="rounded-xl bg-clay-soft px-3 py-2 text-sm text-clay">
          {t("notifications.failing")}
        </p>
      ) : null}
      {stored ? (
        <>
          <label className="flex min-h-11 items-center gap-2 text-sm">
            <input type="checkbox" checked={enabled} onChange={(event) => setEnabled(event.target.checked)} />
            {t("notifications.enabled")}
          </label>
          <div className="flex flex-col gap-2">
            <label className={LABEL} htmlFor="notification-kind">
              {t("notifications.kind")}
            </label>
            <select
              id="notification-kind"
              value={kind}
              onChange={(event) => setKind(event.target.value as AdminReceiver["kind"])}
              className={INPUT}
            >
              <option value="ntfy">{t("notifications.kindNtfy")}</option>
              <option value="webhook">{t("notifications.kindWebhook")}</option>
            </select>
          </div>
          <div className="flex flex-col gap-2">
            <label className={LABEL} htmlFor="notification-address">
              {t("notifications.address")}
            </label>
            <input
              id="notification-address"
              type="url"
              value={address}
              placeholder={t(kind === "ntfy" ? "notifications.addressNtfyExample" : "notifications.addressWebhookExample")}
              onChange={(event) => setAddress(event.target.value)}
              className={INPUT}
            />
          </div>
          <div className="flex flex-col gap-2">
            <label className={LABEL} htmlFor="notification-token">
              {t("notifications.token")}
            </label>
            <input
              id="notification-token"
              type="password"
              autoComplete="new-password"
              value={token}
              disabled={removeToken}
              placeholder={stored.hasToken ? t("settings.openbaoSecretKept") : ""}
              onChange={(event) => setToken(event.target.value)}
              className={INPUT}
            />
            {stored.hasToken ? (
              <label className="flex min-h-11 items-center gap-2 text-sm">
                <input type="checkbox" checked={removeToken} onChange={(event) => setRemoveToken(event.target.checked)} />
                {t("notifications.removeToken")}
              </label>
            ) : null}
          </div>
        </>
      ) : null}
      {notice ? (
        <p
          role={notice.ok ? "status" : "alert"}
          className={`rounded-xl px-3 py-2 text-sm ${notice.ok ? "bg-pine-soft text-pine" : "bg-clay-soft text-clay"}`}
        >
          {notice.text}
        </p>
      ) : null}
      {stored ? (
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
            className="min-h-11 rounded-xl bg-sand px-3 py-2 text-sm font-semibold text-ink disabled:opacity-60"
          >
            {t("notifications.test")}
          </button>
        </div>
      ) : null}
    </form>
  );
}
