import { Drawer } from "../components/Drawer";
import { ExportPanel } from "../components/ExportPanel";
import { useI18n } from "../i18n";
import type { Dashboard } from "../types";

export function ExportDrawer({
  open,
  onClose,
  dashboard,
}: {
  open: boolean;
  onClose: () => void;
  dashboard: Dashboard | null;
}) {
  const { t } = useI18n();
  return (
    <Drawer title={t("export.title")} open={open} onClose={onClose}>
      {dashboard ? <ExportPanel accounts={dashboard.accounts} members={dashboard.familyMembers} /> : null}
    </Drawer>
  );
}
