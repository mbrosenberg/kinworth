import { useState } from "react";

import { isErrorCode, memberLabel, useI18n } from "../i18n";
import type {
  AccountInput,
  AccountSnapshot,
  AccountUpdate,
  CashEntry,
  CommandFailure,
  CreateAccountResult,
  CreateCoinResult,
  CryptoInput,
  CryptoRow,
  DeletePreview,
  FamilyMember,
  InstitutionView,
  ManualItemInput,
  ManualRow,
} from "../types";
import { HUB_SECONDARY_BUTTON } from "./HubParts";
import { InstitutionHub } from "./InstitutionHub";
import { ManualItemsPanel } from "./ManualItemsPanel";
import { OverlaySheet } from "./OverlaySheet";

export function ManageDrawer({
  members,
  accounts,
  institutions,
  crypto,
  manuals,
  pending,
  failure,
  onAddMember,
  onRenameMember,
  onDeleteMember,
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
  onImportAccount,
  onOpenAccountPositions,
  onCreateCoin,
  onUpdateCoin,
  onDeleteCoin,
  onSaveCoinPrice,
  onClearCoinPrice,
  onCreateManual,
  onUpdateManual,
  onDeleteManual,
}: {
  members: FamilyMember[];
  accounts: AccountSnapshot[];
  institutions: InstitutionView[];
  crypto: CryptoRow[];
  manuals: ManualRow[];
  pending: boolean;
  /** The last failed change. It is shown inside the drawer, which covers the page banner on a phone. */
  failure: CommandFailure | null;
  onAddMember: (name: string) => void;
  onRenameMember: (id: number, name: string) => void;
  onDeleteMember: (id: number) => void;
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
  onImportAccount: (accountKey: string) => void;
  onOpenAccountPositions: (accountKey: string) => void;
  onCreateCoin: (input: CryptoInput) => CreateCoinResult;
  onUpdateCoin: (id: number, input: CryptoInput) => void;
  onDeleteCoin: (id: number) => void;
  onSaveCoinPrice: (symbol: string, price: string, currency: string, date: string) => void;
  onClearCoinPrice: (symbol: string) => void;
  onCreateManual: (input: ManualItemInput) => void;
  onUpdateManual: (id: number, input: ManualItemInput) => void;
  onDeleteManual: (id: number) => void;
}) {
  const { t, locale } = useI18n();
  const [newMember, setNewMember] = useState("");
  const [renameId, setRenameId] = useState<number | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [memberToDelete, setMemberToDelete] = useState<FamilyMember | null>(null);
  return (
    <div className="space-y-8">
      {failure ? (
        <p role="alert" className="sticky top-0 z-10 rounded-xl bg-clay-soft px-3 py-2 text-sm text-clay">
          {t(isErrorCode(failure.code) ? `errors.${failure.code}` : "errors.generic")}
        </p>
      ) : null}
      <p className="text-sm text-muted">{t("manage.description")}</p>
      <section className="space-y-3">
        <h3 className="font-serif text-lg tracking-tight">{t("manage.members")}</h3>
        <ul className="space-y-2">
          {members.map((member) => (
            <li key={member.id} className="rounded-xl border border-line px-3 py-2">
              {renameId === member.id ? (
                <div className="flex flex-wrap gap-2">
                  <input
                    value={renameValue}
                    onChange={(event) => setRenameValue(event.target.value)}
                    className="min-w-0 flex-1 rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm"
                    aria-label={t("manage.memberName")}
                  />
                  <button
                    type="button"
                    disabled={pending}
                    onClick={() => {
                      onRenameMember(member.id, renameValue);
                      setRenameId(null);
                    }}
                    className="rounded-xl bg-pine-fill min-h-11 px-3 py-2 text-base sm:text-sm font-semibold text-white"
                  >
                    {t("manage.saveName")}
                  </button>
                </div>
              ) : (
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span>{memberLabel(locale, member.name)}</span>
                  <div className="flex flex-wrap gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        setRenameId(member.id);
                        setRenameValue(member.name);
                      }}
                      className="rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm font-semibold"
                    >
                      {t("manage.rename")}
                    </button>
                    {member.kind !== "joint" ? (
                      <button
                        type="button"
                        disabled={pending}
                        onClick={() => setMemberToDelete(member)}
                        className="rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm font-semibold text-clay"
                      >
                        {t("manage.deleteMember")}
                      </button>
                    ) : null}
                  </div>
                </div>
              )}
            </li>
          ))}
        </ul>
        <div className="flex flex-wrap gap-2">
          <input
            value={newMember}
            onChange={(event) => setNewMember(event.target.value)}
            placeholder={t("manage.memberName")}
            className="min-w-0 flex-1 rounded-xl border border-line min-h-11 px-3 py-2 text-base sm:text-sm"
          />
          <button
            type="button"
            disabled={pending}
            onClick={() => {
              onAddMember(newMember);
              setNewMember("");
            }}
            className="rounded-xl bg-pine-fill min-h-11 px-3 py-2 text-base sm:text-sm font-semibold text-white"
          >
            {t("manage.addMember")}
          </button>
        </div>
      </section>
      <section className="space-y-3">
        <h3 className="font-serif text-lg tracking-tight">{t("hub.title")}</h3>
        <p className="text-sm text-muted">{t("hub.description")}</p>
        <InstitutionHub
          institutions={institutions}
          accounts={accounts}
          crypto={crypto}
          members={members}
          pending={pending}
          onCreateInstitution={onCreateInstitution}
          onRenameInstitution={onRenameInstitution}
          onPreviewInstitutionDelete={onPreviewInstitutionDelete}
          onDeleteInstitution={onDeleteInstitution}
          onCreateAccount={onCreateAccount}
          onUpdateAccount={onUpdateAccount}
          onSaveCash={onSaveCash}
          onSavePillar2Entry={onSavePillar2Entry}
          onDeletePillar2Entry={onDeletePillar2Entry}
          onSaveCashEntry={onSaveCashEntry}
          onDeleteCashEntry={onDeleteCashEntry}
          onPreviewAccountDelete={onPreviewAccountDelete}
          onDeleteAccount={onDeleteAccount}
          onImport={onImportAccount}
          onOpenPositions={onOpenAccountPositions}
          onCreateCoin={onCreateCoin}
          onUpdateCoin={onUpdateCoin}
          onDeleteCoin={onDeleteCoin}
          onSaveCoinPrice={onSaveCoinPrice}
          onClearCoinPrice={onClearCoinPrice}
        />
      </section>
      <ManualItemsPanel
        members={members}
        manuals={manuals}
        pending={pending}
        onUpdateManual={onUpdateManual}
        onCreateManual={onCreateManual}
        onDeleteManual={onDeleteManual}
      />
      <OverlaySheet
        open={memberToDelete !== null}
        onClose={() => setMemberToDelete(null)}
        closeLabel={t("drawer.close")}
        ariaLabel={t("manage.confirmDeleteTitle")}
      >
        {memberToDelete ? (
          <div>
            <h3 className="font-serif text-2xl tracking-tight">{t("manage.confirmDeleteTitle")}</h3>
            <p className="mt-2 text-sm">
              {t("manage.confirmDelete", { name: memberLabel(locale, memberToDelete.name) })}
            </p>
            <div className="mt-4 flex flex-wrap gap-2">
              <button
                type="button"
                disabled={pending}
                onClick={() => {
                  onDeleteMember(memberToDelete.id);
                  setMemberToDelete(null);
                }}
                className="min-h-11 rounded-xl bg-clay px-3 py-2 text-base font-semibold text-white sm:text-sm"
              >
                {t("hub.confirmAction")}
              </button>
              <button type="button" onClick={() => setMemberToDelete(null)} className={HUB_SECONDARY_BUTTON}>
                {t("hub.cancel")}
              </button>
            </div>
          </div>
        ) : null}
      </OverlaySheet>
    </div>
  );
}
