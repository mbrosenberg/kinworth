import { PositionDetail } from "../components/PositionDetail";
import type { Dashboard, IsinAliasView, PositionDetail as Detail } from "../types";
import type { PositionEdits } from "./usePositionEdits";

/** Detail of the open position. The positions list and the account drawer both show it. */
export function OpenPosition({
  detail,
  dashboard,
  aliases,
  edits,
  onManage,
  onDeleted,
  onBack,
}: {
  detail: Detail;
  dashboard: Dashboard;
  aliases: IsinAliasView[];
  /** `null` for someone who may only read. */
  edits: PositionEdits | null;
  onManage: () => void;
  onDeleted: () => void;
  onBack?: () => void;
}) {
  return (
    <PositionDetail
      key={`${detail.kind}-${detail.accountKey}-${detail.instrument}-${detail.price ?? ""}-${detail.ticker ?? ""}`}
      detail={detail}
      baseCurrency={dashboard.headline.baseCurrency}
      accounts={dashboard.accounts}
      members={dashboard.familyMembers}
      pendingTicker={edits?.pendingTicker ?? false}
      pendingPrice={edits?.pendingPrice ?? false}
      pendingAlias={edits?.pendingAlias}
      aliases={aliases}
      portfolioIsins={dashboard.holdings.map((row) => row.isin)}
      onBack={onBack}
      {...(edits && {
        onSaveTicker: (symbol, exchange, currency) => edits.saveTicker(detail, symbol, exchange, currency),
        onSavePrice: (price, currency, date) => edits.savePrice(detail, price, currency, date),
        onClearPrice: () => edits.clearPrice(detail),
        onSaveAlias: (toIsin, note) => edits.saveAlias(detail, toIsin, note),
        onDeleteAlias: edits.deleteAlias,
        onEdit: onManage,
        onDelete: () => {
          edits.deletePosition(detail, dashboard);
          onDeleted();
        },
      })}
    />
  );
}
