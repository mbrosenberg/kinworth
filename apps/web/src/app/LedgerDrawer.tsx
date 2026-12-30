import { Drawer } from "../components/Drawer";
import { ManageDrawer } from "../components/ManageDrawer";
import { useI18n } from "../i18n";
import type { Dashboard } from "../types";
import type { LedgerEdits } from "./ledgerEdits";
import type { Ledger } from "./useLedger";

/** The drawer that edits people, institutions, accounts, coins, and other assets. */
export function LedgerDrawer({
  open,
  onClose,
  dashboard,
  ledger,
  edits,
  onImportAccount,
  onOpenAccountPositions,
}: {
  open: boolean;
  onClose: () => void;
  dashboard: Dashboard | null;
  ledger: Ledger;
  edits: LedgerEdits;
  onImportAccount: (accountKey: string) => void;
  onOpenAccountPositions: (accountKey: string) => void;
}) {
  const { t } = useI18n();
  const { ask, manage, mutate } = ledger;

  return (
    <Drawer title={t("manage.title")} open={open} onClose={onClose}>
      {dashboard ? (
        <ManageDrawer
          members={dashboard.familyMembers}
          accounts={dashboard.accounts}
          institutions={dashboard.institutions ?? []}
          crypto={dashboard.crypto}
          manuals={dashboard.manuals}
          pending={ledger.pending}
          failure={ledger.failure}
          onCreateInstitution={(name) => void manage((client) => client.createInstitution(name))}
          onRenameInstitution={(id, name) => void manage((client) => client.renameInstitution(id, name))}
          onPreviewInstitutionDelete={(id) => ask((client) => client.previewInstitutionDelete(id))}
          onDeleteInstitution={(id) => void manage((client) => client.deleteInstitution(id))}
          onSaveCash={(accountKey, currency, amount) => void edits.saveCash(accountKey, currency, amount)}
          onSavePillar2Entry={edits.savePillar2Entry}
          onDeletePillar2Entry={(accountKey, year) => void edits.deletePillar2Entry(accountKey, year)}
          onSaveCashEntry={(accountKey, entry) =>
            void ledger.confirmChange((client) => client.saveCashEntry(accountKey, entry))
          }
          onDeleteCashEntry={(accountKey, entry) => void edits.deleteCashEntry(accountKey, entry)}
          onPreviewAccountDelete={(accountKey) => ask((client) => client.previewAccountDelete(accountKey))}
          onDeleteAccount={(accountKey) => void manage((client) => client.deleteAccount(accountKey))}
          onImportAccount={onImportAccount}
          onOpenAccountPositions={onOpenAccountPositions}
          onAddMember={(name) => void manage((client) => client.createFamilyMember(name))}
          onRenameMember={(id, name) => void manage((client) => client.renameFamilyMember(id, name))}
          onDeleteMember={(id) => void mutate((client) => client.deleteFamilyMember(id))}
          onCreateAccount={(input) => manage((client) => client.createAccount(input))}
          onUpdateAccount={(accountKey, input) => void manage((client) => client.updateAccount(accountKey, input))}
          onCreateCoin={(input) => manage((client) => client.createCrypto(input))}
          onUpdateCoin={(id, input) => void edits.updateCoin(id, input)}
          onDeleteCoin={(id) => void edits.deleteCoin(id)}
          onSaveCoinPrice={(symbol, price, currency, date) =>
            void mutate((client) => client.setCryptoPrice(symbol, price, currency, date))
          }
          onClearCoinPrice={(symbol) => void mutate((client) => client.clearManualPrice({ symbol }))}
          onCreateManual={edits.createManual}
          onUpdateManual={(id, input) => void edits.updateManual(id, input)}
          onDeleteManual={(id) => void edits.deleteManual(id)}
        />
      ) : null}
    </Drawer>
  );
}
