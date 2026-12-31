import { useI18n } from "../i18n";

export function EmptyState({
  canEdit,
  onCreate,
  kind = "positions",
}: {
  /** Someone who may only read is not told to add something. */
  canEdit: boolean;
  onCreate?: () => void;
  kind?: "positions" | "ledger";
}) {
  const { t } = useI18n();
  const title = kind === "ledger" ? t("hub.emptyTitle") : t("empty.title");
  const body = kind === "ledger" ? t("hub.emptyBody") : t("empty.body");
  const action = kind === "ledger" ? t("hub.emptyAction") : t("empty.action");
  return (
    <section className="rounded-2xl border border-line bg-card px-6 py-8">
      <div className="empty-mark" aria-hidden="true" />
      <h2 className="mt-4 font-serif text-2xl tracking-tight">{title}</h2>
      {canEdit ? <p className="mt-2 max-w-xl text-sm text-muted">{body}</p> : null}
      {onCreate ? (
        <button
          type="button"
          onClick={onCreate}
          className="mt-4 inline-flex min-h-11 items-center rounded-full bg-pine-fill px-4 py-2 text-base font-semibold text-white sm:text-sm"
        >
          {action}
        </button>
      ) : null}
    </section>
  );
}
