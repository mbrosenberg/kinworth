import { useEffect, useState } from "react";

import { loadAdminBackups, readFailure, runAdminBackup, saveAdminBackups, type AdminBackups } from "../api";
import { useI18n } from "../i18n";
import { formatDateTime, formatFileSize } from "../i18n/format";

const LABEL = "text-xs font-semibold uppercase tracking-[0.14em] text-muted";
const INPUT = "min-h-11 w-full rounded-xl border border-line bg-paper px-3 py-2 text-sm";

export function BackupPanel() {
  const { t, locale } = useI18n();
  const [view, setView] = useState<AdminBackups | null>(null);
  const [enabled, setEnabled] = useState(true);
  const [time, setTime] = useState("");
  const [keep, setKeep] = useState("");
  const [notice, setNotice] = useState<{ ok: boolean; text: string } | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    loadAdminBackups()
      .then((next) => {
        if (!cancelled) {
          setView(next);
          setEnabled(next.enabled);
          setTime(next.time);
          setKeep(String(next.keep));
        }
      })
      .catch((err: unknown) => {
        if (!cancelled) {
          setNotice({ ok: false, text: readFailure(err).detail || t("backups.failed") });
        }
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function run(action: typeof loadAdminBackups, done?: string) {
    setBusy(true);
    setNotice(null);
    try {
      setView(await action());
      if (done) {
        setNotice({ ok: true, text: done });
      }
    } catch (err) {
      setNotice({ ok: false, text: readFailure(err).detail || t("backups.failed") });
    } finally {
      setBusy(false);
    }
  }

  function save() {
    const count = Number(keep);
    if (!/^\d{1,2}:\d{2}$/.test(time.trim())) {
      setNotice({ ok: false, text: t("settings.invalidTime") });
    } else if (!Number.isInteger(count) || count < 1 || count > 365) {
      setNotice({ ok: false, text: t("backups.invalidKeep") });
    } else {
      void run(() => saveAdminBackups({ enabled, time, keep: count }), t("settings.saved"));
    }
  }

  return (
    <div className="mt-4 flex flex-col gap-4">
      {notice ? (
        <p
          role={notice.ok ? "status" : "alert"}
          className={`rounded-xl px-3 py-2 text-sm ${notice.ok ? "bg-pine-soft text-pine" : "bg-clay-soft text-clay"}`}
        >
          {notice.text}
        </p>
      ) : null}
      {view ? (
        <>
          <BackupState view={view} />
          <p className="break-words text-sm text-muted">
            {t(view.encrypted ? "backups.intro" : "backups.introPlaintext", { folder: view.folder })}
          </p>
          <form
            className="flex flex-col gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              save();
            }}
          >
            <label className="flex min-h-11 items-center gap-2 text-sm">
              <input type="checkbox" checked={enabled} onChange={(event) => setEnabled(event.target.checked)} />
              {t("backups.enabled")}
            </label>
            <div className="grid gap-4 md:grid-cols-2">
              <div className="flex min-w-0 flex-col gap-2">
                <label className={LABEL} htmlFor="backup-time">
                  {t("backups.time", { timezone: view.timezone })}
                </label>
                <input id="backup-time" value={time} onChange={(event) => setTime(event.target.value)} className={INPUT} />
              </div>
              <div className="flex min-w-0 flex-col gap-2">
                <label className={LABEL} htmlFor="backup-keep">
                  {t("backups.keep")}
                </label>
                <input
                  id="backup-keep"
                  inputMode="numeric"
                  value={keep}
                  onChange={(event) => setKeep(event.target.value)}
                  className={INPUT}
                />
              </div>
            </div>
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
                onClick={() => void run(runAdminBackup)}
                className="min-h-11 rounded-xl bg-sand px-3 py-2 text-sm font-semibold text-ink disabled:opacity-60"
              >
                {t("backups.runNow")}
              </button>
            </div>
          </form>
          {view.backups.length > 0 ? (
            <section>
              <h2 className="font-serif text-lg text-ink">{t("backups.list")}</h2>
              <ul className="mt-2 flex flex-col">
                {view.backups.map((file) => (
                  <li key={file.name} className="flex flex-wrap items-center gap-x-4 border-t border-line text-sm">
                    <span className="min-w-0 flex-1 text-ink">{formatDateTime(locale, file.at)}</span>
                    <span className="text-muted">{formatFileSize(file.size)}</span>
                    <a
                      href={`/api/admin/backups/${file.name}`}
                      download={file.name}
                      className="flex min-h-11 items-center font-semibold text-pine"
                    >
                      {t("backups.download")}
                    </a>
                  </li>
                ))}
              </ul>
            </section>
          ) : null}
        </>
      ) : null}
    </div>
  );
}

/** What happened last, as a warning when the ledger is not backed up as it should be. */
function BackupState({ view }: { view: AdminBackups }) {
  const { t, locale } = useI18n();
  const last = view.lastResult;
  const newest = view.backups[0];
  const failed = last !== null && !last.ok;
  const overdue = view.enabled && view.overdue;
  if (!failed && !overdue) {
    return (
      <p role="status" className="rounded-xl bg-pine-soft px-3 py-2 text-sm text-pine">
        {newest ? t("backups.lastOk", { at: formatDateTime(locale, newest.at) }) : t("backups.none")}
      </p>
    );
  }
  return (
    <div role="alert" className="rounded-xl bg-clay-soft px-3 py-2 text-sm text-clay">
      {failed ? <p>{t("backups.lastFailed", { at: formatDateTime(locale, last.at) })}</p> : null}
      {failed && last.detail ? <p className="mt-1 break-words text-xs">{last.detail}</p> : null}
      {overdue ? <p>{t("backups.overdue")}</p> : null}
      {newest ? <p>{t("backups.lastOk", { at: formatDateTime(locale, newest.at) })}</p> : null}
    </div>
  );
}
