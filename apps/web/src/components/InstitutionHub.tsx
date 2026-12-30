import { useMemo, useState } from "react";

import { addDecimal } from "../decimal";
import { formatAccountDisplayLabel } from "../accountDisplay";
import { accountLabel, memberLabel, useI18n, type MessageKey } from "../i18n";
import { formatMoney } from "../i18n/format";
import type {
  AccountInput,
  AccountKind,
  AccountPillar,
  AccountSnapshot,
  AccountUpdate,
  CashEntry,
  CreateAccountResult,
  CreateCoinResult,
  CryptoInput,
  CryptoRow,
  DeleteImpact,
  DeletePreview,
  FamilyMember,
  InstitutionView,
} from "../types";
import { accountValue, fxRatesFromAccounts } from "./hubFormat";
import { HubCashHistory } from "./HubCashHistory";
import { HubCashLines } from "./HubCashLines";
import { HubCryptoWallet } from "./HubCryptoWallet";
import { HubPillar2Years, pillar2StandYear, showsPillar2Years } from "./HubPillar2Years";
import {
  Badge,
  HUB_INPUT,
  HUB_PILL_BUTTON,
  HUB_PRIMARY_BUTTON,
  HUB_SECONDARY_BUTTON,
  IconButton,
  TrashIcon,
  type BadgeTone,
} from "./HubParts";
import { OverlaySheet } from "./OverlaySheet";

type HubInstitution = {
  id: number | null;
  name: string;
};

type HubGroup = HubInstitution & { accounts: AccountSnapshot[]; total: string };

const ACCOUNT_KINDS: Array<{ kind: AccountKind; label: MessageKey; tone: BadgeTone }> = [
  { kind: "cash", label: "hub.cashKind", tone: "cash" },
  { kind: "broker", label: "hub.depotKind", tone: "depot" },
  { kind: "crypto", label: "hub.walletKind", tone: "wallet" },
];

const PILLARS: Array<{ pillar: AccountPillar; label: MessageKey }> = [
  { pillar: "free_assets", label: "accounts.free" },
  { pillar: "pillar3a", label: "accounts.pillar" },
  { pillar: "pillar2", label: "pillars.pillar2Title" },
];

/**
 * The one place to manage institutions and what they hold: bank accounts,
 * depots, and crypto wallets, each with its cash lines or coins inline.
 */
export function InstitutionHub({
  institutions,
  accounts,
  crypto,
  members,
  pending,
  onCreateInstitution,
  onRenameInstitution,
  onPreviewInstitutionDelete,
  onDeleteInstitution,
  onCreateAccount,
  onUpdateAccount,
  onSaveCash,
  onSavePillar2Entry,
  onDeletePillar2Entry,
  onSaveCashEntry,
  onDeleteCashEntry,
  onPreviewAccountDelete,
  onDeleteAccount,
  onImport,
  onOpenPositions,
  onCreateCoin,
  onUpdateCoin,
  onDeleteCoin,
  onSaveCoinPrice,
  onClearCoinPrice,
}: {
  institutions: InstitutionView[];
  accounts: AccountSnapshot[];
  crypto: CryptoRow[];
  members: FamilyMember[];
  pending: boolean;
  onCreateInstitution: (name: string) => void;
  onRenameInstitution: (id: number, name: string) => void;
  onPreviewInstitutionDelete: (id: number) => DeletePreview;
  onDeleteInstitution: (id: number) => void;
  onCreateAccount: (input: AccountInput) => CreateAccountResult;
  onUpdateAccount: (accountKey: string, input: AccountUpdate) => void;
  onSaveCash: (accountKey: string, currency: string, amount: string) => void;
  onSavePillar2Entry: (accountKey: string, year: number, valueChf: string) => void;
  onDeletePillar2Entry: (accountKey: string, year: number) => void;
  onSaveCashEntry: (accountKey: string, entry: CashEntry) => void;
  onDeleteCashEntry: (accountKey: string, entry: CashEntry) => void;
  onPreviewAccountDelete: (accountKey: string) => DeletePreview;
  onDeleteAccount: (accountKey: string) => void;
  onImport: (accountKey: string) => void;
  onOpenPositions: (accountKey: string) => void;
  onCreateCoin: (input: CryptoInput) => CreateCoinResult;
  onUpdateCoin: (id: number, input: CryptoInput) => void;
  onDeleteCoin: (id: number) => void;
  onSaveCoinPrice: (symbol: string, price: string, currency: string, date: string) => void;
  onClearCoinPrice: (symbol: string) => void;
}) {
  const { t, locale } = useI18n();
  const rates = useMemo(() => fxRatesFromAccounts(accounts), [accounts]);
  const wallets = useMemo(() => accounts.filter((account) => account.kind === "crypto"), [accounts]);
  const groups = useMemo(
    () => groupInstitutions(institutions, accounts, t("hub.unassigned")),
    [institutions, accounts, t],
  );
  const [filter, setFilter] = useState<string>("all");
  const [creatingInstitution, setCreatingInstitution] = useState(false);
  const [institutionName, setInstitutionName] = useState("");
  const [renamingId, setRenamingId] = useState<number | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [accountForm, setAccountForm] = useState<AccountInput | null>(null);
  const [editingKey, setEditingKey] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<{
    kind: "account" | "institution";
    id: string;
    impact: DeleteImpact;
  } | null>(null);

  const visibleGroups =
    filter === "all" ? groups : groups.filter((group) => groupKey(group) === filter);
  const empty = institutions.length === 0 && accounts.length === 0;

  async function askDeleteInstitution(id: number) {
    const impact = await onPreviewInstitutionDelete(id);
    setConfirm({ kind: "institution", id: String(id), impact });
  }

  async function askDeleteAccount(accountKey: string) {
    const impact = await onPreviewAccountDelete(accountKey);
    setConfirm({ kind: "account", id: accountKey, impact });
  }

  async function submitAccountForm() {
    if (!accountForm?.name.trim()) {
      return;
    }
    const created = await onCreateAccount({
      ...accountForm,
      name: accountForm.name.trim(),
      category: pillarForKind(accountForm.kind, accountForm.category),
      institution: accountForm.institution?.trim() || null,
    });
    if (created !== false) {
      setAccountForm(null);
    }
  }

  return (
    <div className="space-y-4">
      <div className="flex items-center gap-2">
        <div className="flex min-w-0 flex-1 gap-2 overflow-x-auto pb-1">
          <FilterChip active={filter === "all"} onClick={() => setFilter("all")} label={t("hub.all")} />
          {groups
            .filter((group) => group.id !== null)
            .map((group) => (
              <FilterChip
                key={groupKey(group)}
                active={filter === groupKey(group)}
                onClick={() => setFilter(groupKey(group))}
                label={group.name}
              />
            ))}
        </div>
        <button
          type="button"
          onClick={() => {
            setCreatingInstitution(true);
            setInstitutionName("");
          }}
          className="inline-flex min-h-11 shrink-0 items-center rounded-full border border-pine px-3 py-2 text-base font-semibold text-pine sm:text-sm"
        >
          {t("hub.addInstitution")}
        </button>
      </div>

      {creatingInstitution ? (
        <form
          className="flex flex-wrap gap-2 rounded-2xl border border-line bg-card p-3"
          onSubmit={(event) => {
            event.preventDefault();
            if (!institutionName.trim()) {
              return;
            }
            onCreateInstitution(institutionName.trim());
            setCreatingInstitution(false);
            setInstitutionName("");
          }}
        >
          <input
            value={institutionName}
            onChange={(event) => setInstitutionName(event.target.value)}
            placeholder={t("hub.institutionName")}
            aria-label={t("hub.institutionName")}
            className={`${HUB_INPUT} flex-1`}
          />
          <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
            {t("hub.createInstitution")}
          </button>
        </form>
      ) : null}

      {empty ? (
        <section className="rounded-2xl border border-dashed border-line bg-card px-5 py-8 text-center">
          <h3 className="font-serif text-2xl tracking-tight">{t("hub.emptyTitle")}</h3>
          <p className="mt-2 text-sm text-muted">{t("hub.emptyBody")}</p>
          <button
            type="button"
            onClick={() => {
              setCreatingInstitution(true);
              setInstitutionName("");
            }}
            className="mt-4 inline-flex min-h-11 items-center rounded-full bg-pine-fill px-4 py-2 text-base font-semibold text-white sm:text-sm"
          >
            {t("hub.emptyAction")}
          </button>
        </section>
      ) : (
        visibleGroups.map((group) => (
          <section key={groupKey(group)} className="overflow-hidden rounded-2xl border border-line bg-card">
            <div className="flex flex-wrap items-center justify-between gap-2 border-b border-line px-4 py-3">
              {renamingId === group.id && group.id !== null ? (
                <form
                  className="flex min-w-0 flex-1 flex-wrap gap-2"
                  onSubmit={(event) => {
                    event.preventDefault();
                    if (group.id !== null && renameValue.trim()) {
                      onRenameInstitution(group.id, renameValue.trim());
                    }
                    setRenamingId(null);
                  }}
                >
                  <input
                    value={renameValue}
                    onChange={(event) => setRenameValue(event.target.value)}
                    aria-label={t("hub.renameInstitution")}
                    className={`${HUB_INPUT} flex-1`}
                  />
                  <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
                    {t("hub.save")}
                  </button>
                </form>
              ) : (
                <>
                  <h3 className="font-semibold">{group.name}</h3>
                  <div className="flex items-center gap-2">
                    <p className="text-sm font-semibold text-muted">
                      {t("hub.total", { amount: formatMoney(locale, group.total) })}
                    </p>
                    {group.id !== null ? (
                      <>
                        <IconButton
                          label={t("hub.renameInstitution")}
                          onClick={() => {
                            setRenamingId(group.id);
                            setRenameValue(group.name);
                          }}
                        >
                          ✎
                        </IconButton>
                        <IconButton
                          label={t("hub.deleteInstitution")}
                          danger
                          onClick={() => {
                            void askDeleteInstitution(group.id as number);
                          }}
                        >
                          <TrashIcon />
                        </IconButton>
                      </>
                    ) : null}
                  </div>
                </>
              )}
            </div>
            <ul>
              {group.accounts.map((account) => (
                <li key={account.key} className="border-b border-line px-4 py-3 last:border-b-0">
                  {editingKey === account.key ? (
                    <AccountEditForm
                      account={account}
                      members={members}
                      institutions={institutions}
                      pending={pending}
                      onCancel={() => setEditingKey(null)}
                      onSave={(input) => {
                        onUpdateAccount(account.key, input);
                        setEditingKey(null);
                      }}
                    />
                  ) : (
                    <AccountRow
                      account={account}
                      coins={crypto.filter((coin) => coin.accountKey === account.key)}
                      wallets={wallets}
                      members={members}
                      rates={rates}
                      pending={pending}
                      onSaveCash={onSaveCash}
                      onSavePillar2Entry={onSavePillar2Entry}
                      onDeletePillar2Entry={onDeletePillar2Entry}
                      onSaveCashEntry={onSaveCashEntry}
                      onDeleteCashEntry={onDeleteCashEntry}
                      onEdit={() => setEditingKey(account.key)}
                      onDelete={() => {
                        void askDeleteAccount(account.key);
                      }}
                      onImport={() => onImport(account.key)}
                      onOpenPositions={() => onOpenPositions(account.key)}
                      onCreateCoin={onCreateCoin}
                      onUpdateCoin={onUpdateCoin}
                      onDeleteCoin={onDeleteCoin}
                      onSaveCoinPrice={onSaveCoinPrice}
                      onClearCoinPrice={onClearCoinPrice}
                    />
                  )}
                </li>
              ))}
            </ul>
            <div className="space-y-3 px-4 py-3">
              <button
                type="button"
                onClick={() =>
                  setAccountForm({
                    name: "",
                    kind: "cash",
                    category: "free_assets",
                    ownerId: members[0]?.id ?? null,
                    institution: group.id === null ? "" : group.name,
                  })
                }
                className={HUB_PILL_BUTTON}
              >
                {t("hub.addAccount")}
              </button>
              {accountForm && (accountForm.institution ?? "") === (group.id === null ? "" : group.name) ? (
                <AccountCreateForm
                  value={accountForm}
                  members={members}
                  institutions={institutions}
                  pending={pending}
                  onChange={setAccountForm}
                  onCancel={() => setAccountForm(null)}
                  onSubmit={() => {
                    void submitAccountForm();
                  }}
                />
              ) : null}
            </div>
          </section>
        ))
      )}

      <OverlaySheet
        open={confirm !== null}
        onClose={() => setConfirm(null)}
        closeLabel={t("drawer.close")}
        ariaLabel={t("hub.confirmTitle")}
      >
        {confirm ? (
          <div>
            <h3 className="font-serif text-2xl tracking-tight">{t("hub.confirmTitle")}</h3>
            <p className="mt-2 text-sm">
              {confirm.kind === "institution"
                ? t("hub.confirmInstitution", { name: confirm.impact.name })
                : t("hub.confirmAccount", { name: confirm.impact.name })}
            </p>
            <ul className="mt-3 space-y-1 text-sm text-muted">
              {impactLines(confirm.impact, showsCoinImpact(confirm, accounts)).map((line) => (
                <li key={line.one}>
                  {line.count === 1 ? t(line.one) : t(line.many, { count: String(line.count) })}
                </li>
              ))}
            </ul>
            <div className="mt-4 flex flex-wrap gap-2">
              <button
                type="button"
                disabled={pending}
                onClick={() => {
                  if (confirm.kind === "institution") {
                    onDeleteInstitution(Number(confirm.id));
                  } else {
                    onDeleteAccount(confirm.id);
                  }
                  setConfirm(null);
                }}
                className="min-h-11 rounded-xl bg-clay px-3 py-2 text-base font-semibold text-white sm:text-sm"
              >
                {t("hub.confirmAction")}
              </button>
              <button type="button" onClick={() => setConfirm(null)} className={HUB_SECONDARY_BUTTON}>
                {t("hub.cancel")}
              </button>
            </div>
          </div>
        ) : null}
      </OverlaySheet>
    </div>
  );
}

function FilterChip({
  active,
  label,
  onClick,
}: {
  active: boolean;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={`inline-flex min-h-11 shrink-0 items-center rounded-full px-3 py-2 text-base font-semibold sm:text-sm ${
        active ? "bg-ink text-paper" : "border border-line bg-card text-ink"
      }`}
    >
      {label}
    </button>
  );
}

function AccountRow({
  account,
  coins,
  wallets,
  members,
  rates,
  pending,
  onSaveCash,
  onSavePillar2Entry,
  onDeletePillar2Entry,
  onSaveCashEntry,
  onDeleteCashEntry,
  onEdit,
  onDelete,
  onImport,
  onOpenPositions,
  onCreateCoin,
  onUpdateCoin,
  onDeleteCoin,
  onSaveCoinPrice,
  onClearCoinPrice,
}: {
  account: AccountSnapshot;
  coins: CryptoRow[];
  wallets: AccountSnapshot[];
  members: FamilyMember[];
  rates: Record<string, number>;
  pending: boolean;
  onSaveCash: (accountKey: string, currency: string, amount: string) => void;
  onSavePillar2Entry: (accountKey: string, year: number, valueChf: string) => void;
  onDeletePillar2Entry: (accountKey: string, year: number) => void;
  onSaveCashEntry: (accountKey: string, entry: CashEntry) => void;
  onDeleteCashEntry: (accountKey: string, entry: CashEntry) => void;
  onEdit: () => void;
  onDelete: () => void;
  onImport: () => void;
  onOpenPositions: () => void;
  onCreateCoin: (input: CryptoInput) => CreateCoinResult;
  onUpdateCoin: (id: number, input: CryptoInput) => void;
  onDeleteCoin: (id: number) => void;
  onSaveCoinPrice: (symbol: string, price: string, currency: string, date: string) => void;
  onClearCoinPrice: (symbol: string) => void;
}) {
  const { t, locale } = useI18n();
  const owner = members.find((member) => member.id === account.ownerId);
  const kind = kindOption(account.kind);
  const pillar = pillarOption(account);
  const value = accountValue(account);
  const standYear = pillar2StandYear(account);
  const pillar2Cash = showsPillar2Years(account);
  const hideCash = pillar2Cash && (account.pillar2Entries?.length ?? 0) > 0;

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div className="min-w-0">
          <p className="font-semibold">{formatAccountDisplayLabel(account, members, locale)}</p>
          <div className="mt-1 flex flex-wrap gap-1.5">
            <Badge tone={kind.tone}>{t(kind.label)}</Badge>
            <Badge tone={pillar.pillar === "free_assets" ? "free" : "pillar"}>{t(pillar.label)}</Badge>
            {owner ? <Badge tone="owner">{memberLabel(locale, owner.name)}</Badge> : null}
          </div>
        </div>
        <div className="ml-auto flex items-center gap-2">
          {standYear !== null ? <Badge tone="pillar">{t("hub.pillar2Stand", { year: String(standYear) })}</Badge> : null}
          <p className="text-sm font-semibold">
            {value === null ? t("common.notAvailable") : t("hub.total", { amount: formatMoney(locale, value) })}
          </p>
          <IconButton label={t("hub.edit")} onClick={onEdit}>
            ✎
          </IconButton>
          <IconButton label={t("hub.delete")} onClick={onDelete} danger>
            <TrashIcon />
          </IconButton>
        </div>
      </div>
      {account.kind === "crypto" ? (
        <HubCryptoWallet
          account={account}
          coins={coins}
          wallets={wallets}
          members={members}
          pending={pending}
          onCreateCoin={onCreateCoin}
          onUpdateCoin={onUpdateCoin}
          onDeleteCoin={onDeleteCoin}
          onSaveCoinPrice={onSaveCoinPrice}
          onClearCoinPrice={onClearCoinPrice}
        />
      ) : hideCash ? null : (
        <HubCashLines
          account={account}
          rates={rates}
          pending={pending}
          onSaveCash={onSaveCash}
          actions={
            account.kind === "broker" ? (
              <>
                <button type="button" onClick={onImport} className={HUB_PILL_BUTTON}>
                  {t("hub.importCsv")}
                </button>
                <button type="button" onClick={onOpenPositions} className={HUB_PILL_BUTTON}>
                  {t("hub.positions")}
                </button>
              </>
            ) : null
          }
        />
      )}
      {account.kind === "crypto" || hideCash ? null : (
        <HubCashHistory account={account} pending={pending} onSave={onSaveCashEntry} onDelete={onDeleteCashEntry} />
      )}
      {pillar2Cash ? (
        <HubPillar2Years
          account={account}
          pending={pending}
          onSave={onSavePillar2Entry}
          onDelete={onDeletePillar2Entry}
        />
      ) : null}
    </div>
  );
}

function AccountCreateForm({
  value,
  members,
  institutions,
  pending,
  onChange,
  onCancel,
  onSubmit,
}: {
  value: AccountInput;
  members: FamilyMember[];
  institutions: InstitutionView[];
  pending: boolean;
  onChange: (value: AccountInput) => void;
  onCancel: () => void;
  onSubmit: () => void;
}) {
  const { t } = useI18n();
  return (
    <form
      className="grid gap-2 rounded-2xl border border-line bg-card p-3 sm:grid-cols-2"
      onSubmit={(event) => {
        event.preventDefault();
        onSubmit();
      }}
    >
      <p className="font-semibold sm:col-span-2">{t("hub.createAccountTitle")}</p>
      <input
        value={value.name}
        onChange={(event) => onChange({ ...value, name: event.target.value })}
        placeholder={t("manage.accountName")}
        aria-label={t("manage.accountName")}
        className={HUB_INPUT}
      />
      <select
        value={value.institution ?? ""}
        onChange={(event) => onChange({ ...value, institution: event.target.value })}
        aria-label={t("manage.institution")}
        className={HUB_INPUT}
      >
        <option value="">{t("hub.unassigned")}</option>
        {institutions.map((institution) => (
          <option key={institution.id} value={institution.name}>
            {institution.name}
          </option>
        ))}
      </select>
      <select
        value={value.kind}
        onChange={(event) =>
          onChange({
            ...value,
            kind: event.target.value,
            category: pillarForKind(event.target.value, value.category),
          })
        }
        aria-label={t("manage.accountKind")}
        className={HUB_INPUT}
      >
        {ACCOUNT_KINDS.map((option) => (
          <option key={option.kind} value={option.kind}>
            {t(option.label)}
          </option>
        ))}
      </select>
      {value.kind === "crypto" ? null : (
        <PillarSelect
          value={value.category ?? "free_assets"}
          onChange={(category) => onChange({ ...value, category })}
        />
      )}
      <OwnerSelect
        value={value.ownerId ?? members[0]?.id ?? 0}
        members={members}
        onChange={(ownerId) => onChange({ ...value, ownerId })}
      />
      <div className="flex flex-wrap gap-2 sm:col-span-2">
        <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
          {t("manage.addAccount")}
        </button>
        <button type="button" onClick={onCancel} className={HUB_SECONDARY_BUTTON}>
          {t("hub.cancel")}
        </button>
      </div>
    </form>
  );
}

function AccountEditForm({
  account,
  members,
  institutions,
  pending,
  onCancel,
  onSave,
}: {
  account: AccountSnapshot;
  members: FamilyMember[];
  institutions: InstitutionView[];
  pending: boolean;
  onCancel: () => void;
  onSave: (input: AccountUpdate) => void;
}) {
  const { t, locale } = useI18n();
  const shownName = accountLabel(locale, account.key, account.name);
  const [name, setName] = useState(shownName);
  const [institution, setInstitution] = useState(account.institution ?? "");
  const [category, setCategory] = useState<string>(pillarOption(account).pillar);
  const [ownerId, setOwnerId] = useState(account.ownerId ?? members[0]?.id ?? 0);

  return (
    <form
      className="grid gap-2 sm:grid-cols-2"
      onSubmit={(event) => {
        event.preventDefault();
        onSave({
          name: name.trim() || account.name,
          displayName: name.trim() || account.name,
          category: pillarForKind(account.kind, category),
          ownerId,
          institution,
        });
      }}
    >
      <p className="font-semibold sm:col-span-2">{t("hub.editAccountTitle")}</p>
      <input
        value={name}
        onChange={(event) => setName(event.target.value)}
        aria-label={t("manage.accountName")}
        className={HUB_INPUT}
      />
      <select
        value={institution}
        onChange={(event) => setInstitution(event.target.value)}
        aria-label={t("manage.institution")}
        className={HUB_INPUT}
      >
        <option value="">{t("hub.unassigned")}</option>
        {institutions.map((item) => (
          <option key={item.id} value={item.name}>
            {item.name}
          </option>
        ))}
      </select>
      {account.kind === "crypto" ? null : <PillarSelect value={category} onChange={setCategory} />}
      <OwnerSelect value={ownerId} members={members} onChange={setOwnerId} />
      <div className="flex flex-wrap gap-2 sm:col-span-2">
        <button type="submit" disabled={pending} className={HUB_PRIMARY_BUTTON}>
          {t("hub.save")}
        </button>
        <button type="button" onClick={onCancel} className={HUB_SECONDARY_BUTTON}>
          {t("hub.cancel")}
        </button>
      </div>
    </form>
  );
}

function PillarSelect({ value, onChange }: { value: string; onChange: (pillar: AccountPillar) => void }) {
  const { t } = useI18n();
  return (
    <select
      value={value}
      onChange={(event) => onChange(pillarForKind("cash", event.target.value))}
      aria-label={t("hub.pillar")}
      className={HUB_INPUT}
    >
      {PILLARS.map((option) => (
        <option key={option.pillar} value={option.pillar}>
          {t(option.label)}
        </option>
      ))}
    </select>
  );
}

function OwnerSelect({
  value,
  members,
  onChange,
}: {
  value: number;
  members: FamilyMember[];
  onChange: (ownerId: number) => void;
}) {
  const { t, locale } = useI18n();
  return (
    <select
      value={value}
      onChange={(event) => onChange(Number(event.target.value))}
      aria-label={t("manage.owner")}
      className={HUB_INPUT}
    >
      {members.map((member) => (
        <option key={member.id} value={member.id}>
          {memberLabel(locale, member.name)}
        </option>
      ))}
    </select>
  );
}

function groupInstitutions(
  institutions: InstitutionView[],
  accounts: AccountSnapshot[],
  unassignedLabel: string,
): HubGroup[] {
  const groups: HubGroup[] = institutions.map((institution) => ({
    id: institution.id,
    name: institution.name,
    accounts: accounts.filter(
      (account) =>
        account.institutionId === institution.id ||
        (account.institutionId == null && account.institution === institution.name),
    ),
    total: "0",
  }));
  const assigned = new Set(groups.flatMap((group) => group.accounts.map((account) => account.key)));
  const leftover = accounts.filter((account) => !assigned.has(account.key));
  if (leftover.length > 0) {
    groups.push({
      id: null,
      name: unassignedLabel,
      accounts: leftover,
      total: "0",
    });
  }
  return groups.map((group) => ({
    ...group,
    total: group.accounts.reduce((sum, account) => addDecimal(sum, accountValue(account) ?? "0"), "0"),
  }));
}

function groupKey(group: HubInstitution): string {
  return group.id === null ? "unassigned" : String(group.id);
}

function kindOption(kind: string): (typeof ACCOUNT_KINDS)[number] {
  return ACCOUNT_KINDS.find((option) => option.kind === kind) ?? ACCOUNT_KINDS[1];
}

function pillarOption(account: AccountSnapshot): (typeof PILLARS)[number] {
  const pillar = pillarForKind(account.kind, account.category);
  return PILLARS.find((option) => option.pillar === pillar) ?? PILLARS[0];
}

/** Bank accounts and depots choose any pillar. A crypto wallet is always free assets. */
function pillarForKind(kind: string, category: string | null | undefined): AccountPillar {
  if (kind === "crypto") {
    return "free_assets";
  }
  return category === "pillar3a" || category === "pillar2" ? category : "free_assets";
}

interface ImpactLine {
  count: number;
  one: MessageKey;
  many: MessageKey;
}

function impactLines(impact: DeleteImpact, withCoins: boolean): ImpactLine[] {
  const lines: ImpactLine[] = [
    { count: impact.accountCount, one: "hub.impactAccountsOne", many: "hub.impactAccounts" },
    { count: impact.transactionCount, one: "hub.impactTransactionsOne", many: "hub.impactTransactions" },
    { count: impact.positionCount, one: "hub.impactPositionsOne", many: "hub.impactPositions" },
    { count: impact.cashBalanceCount, one: "hub.impactCashOne", many: "hub.impactCash" },
    { count: impact.importBatchCount, one: "hub.impactImportsOne", many: "hub.impactImports" },
    { count: impact.pillar2EntryCount ?? 0, one: "hub.impactPillar2One", many: "hub.impactPillar2" },
  ];
  if (withCoins) {
    lines.push({
      count: impact.cryptoHoldingCount ?? 0,
      one: "hub.impactCryptoOne",
      many: "hub.impactCrypto",
    });
  }
  return lines;
}

/** The coin count is listed for a crypto wallet, and for anything else that would delete coins. */
function showsCoinImpact(
  confirm: { kind: "account" | "institution"; id: string; impact: DeleteImpact },
  accounts: AccountSnapshot[],
): boolean {
  if ((confirm.impact.cryptoHoldingCount ?? 0) > 0) {
    return true;
  }
  if (confirm.kind === "institution") {
    const institutionId = Number(confirm.id);
    return accounts.some((account) => account.kind === "crypto" && account.institutionId === institutionId);
  }
  return accounts.some((account) => account.key === confirm.id && account.kind === "crypto");
}
