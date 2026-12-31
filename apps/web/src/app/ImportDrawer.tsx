import { Drawer } from "../components/Drawer";
import { ImportPanel } from "../components/ImportPanel";
import { useI18n } from "../i18n";
import type { Dashboard } from "../types";
import type { CsvImport } from "./useCsvImport";

export function ImportDrawer({ csvImport, dashboard }: { csvImport: CsvImport; dashboard: Dashboard | null }) {
  const { t } = useI18n();
  return (
    <Drawer title={t("import.title")} open={csvImport.open} onClose={csvImport.close}>
      <ImportPanel
        accountKey={csvImport.accountKey}
        accounts={dashboard?.accounts ?? []}
        members={dashboard?.familyMembers ?? []}
        pending={csvImport.pending}
        awaitingAccount={csvImport.awaitingAccount}
        previewing={csvImport.previewing}
        preview={csvImport.preview}
        fileName={csvImport.file?.name ?? null}
        onAccount={csvImport.chooseAccount}
        onCreateAccount={csvImport.createAccount}
        onFile={csvImport.chooseFile}
        onConfirm={() => {
          void csvImport.confirm();
        }}
        onCancelPreview={csvImport.cancelPreview}
      />
    </Drawer>
  );
}
