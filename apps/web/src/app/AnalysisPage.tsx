import { useMemo, useState } from "react";

import { allocationOf } from "../allocation";
import { ProfilesEditor, TargetsEditor } from "../components/AllocationEditors";
import { AnalysisBoard } from "../components/AnalysisBoard";
import { Drawer } from "../components/Drawer";
import { useI18n } from "../i18n";
import type { Dashboard } from "../types";
import type { Analysis } from "./useAnalysis";
import { WealthSubpage } from "./WealthSubpage";

/** `dashboard` holds what the chosen person owns. */
export function AnalysisPage({
  dashboard,
  analysis,
  canEdit,
  onBack,
}: {
  dashboard: Dashboard;
  analysis: Analysis;
  canEdit: boolean;
  onBack: () => void;
}) {
  const { t } = useI18n();
  const { view, pending } = analysis;
  const [editing, setEditing] = useState<"targets" | "profiles" | null>(null);
  const securities = useMemo(() => (view ? allocationOf(dashboard, view).securities : []), [dashboard, view]);
  const close = () => setEditing(null);

  async function closeAfter(saved: Promise<boolean>) {
    if (await saved) {
      close();
    }
  }

  return (
    <WealthSubpage title={t("analysis.title")} onBack={onBack}>
      {view ? (
        <AnalysisBoard
          dashboard={dashboard}
          analysis={view}
          range={analysis.range}
          pending={pending}
          onRange={analysis.setRange}
          {...(canEdit && {
            onEditTargets: () => setEditing("targets"),
            onEditProfiles: () => setEditing("profiles"),
            onLoadPrices: () => void analysis.loadPrices(),
          })}
        />
      ) : (
        <p className="text-sm text-muted">{t("common.loading")}</p>
      )}
      <Drawer title={t("analysis.editTargets")} open={editing === "targets"} onClose={close}>
        {editing === "targets" && view ? (
          <TargetsEditor
            targets={view.targets}
            pending={pending}
            onSave={(targets) => void closeAfter(analysis.saveTargets(targets))}
            onCancel={close}
          />
        ) : null}
      </Drawer>
      <Drawer title={t("analysis.editProfiles")} open={editing === "profiles"} onClose={close}>
        {editing === "profiles" ? (
          <ProfilesEditor
            securities={securities}
            pending={pending}
            onSave={(changes) => void closeAfter(analysis.saveProfiles(changes))}
            onCancel={close}
          />
        ) : null}
      </Drawer>
    </WealthSubpage>
  );
}
