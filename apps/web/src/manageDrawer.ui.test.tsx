import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { ManageDrawer } from "./components/ManageDrawer";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import type { FamilyMember, ManualRow } from "./types";

function render(node: ReturnType<typeof createElement>): string {
  return renderToStaticMarkup(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
}

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

function legacyPension(): ManualRow {
  return {
    id: 9,
    name: "Legacy Pension",
    category: "pillar2",
    isLiability: false,
    amount: "80",
    currency: "CHF",
    ownerId: 1,
    notes: null,
    institution: null,
    amountBase: "80",
    signedBase: "80",
    missingFx: false,
    updatedAt: "2024-06-01T00:00:00Z",
  };
}

function drawer(manuals: ManualRow[] = []) {
  return createElement(ManageDrawer, {
    members,
    accounts: [],
    institutions: [],
    crypto: [],
    manuals,
    pending: false,
    failure: null,
    onAddMember: () => undefined,
    onRenameMember: () => undefined,
    onDeleteMember: () => undefined,
    onCreateInstitution: () => undefined,
    onRenameInstitution: () => undefined,
    onPreviewInstitutionDelete: async () => ({
      kind: "institution",
      name: "Sample",
      accountCount: 0,
      transactionCount: 0,
      positionCount: 0,
      cashBalanceCount: 0,
      importBatchCount: 0,
      cryptoHoldingCount: 0,
    }),
    onDeleteInstitution: () => undefined,
    onCreateAccount: () => undefined,
    onUpdateAccount: () => undefined,
    onSaveCash: () => undefined,
    onSavePillar2Entry: () => undefined,
    onDeletePillar2Entry: () => undefined,
    onSaveCashEntry: () => undefined,
    onDeleteCashEntry: () => undefined,
    onPreviewAccountDelete: async () => ({
      kind: "account",
      name: "Sample",
      accountCount: 0,
      transactionCount: 0,
      positionCount: 0,
      cashBalanceCount: 0,
      importBatchCount: 0,
      cryptoHoldingCount: 0,
    }),
    onDeleteAccount: () => undefined,
    onImportAccount: () => undefined,
    onOpenAccountPositions: () => undefined,
    onCreateCoin: () => undefined,
    onUpdateCoin: () => undefined,
    onDeleteCoin: () => undefined,
    onSaveCoinPrice: () => undefined,
    onClearCoinPrice: () => undefined,
    onCreateManual: () => undefined,
    onUpdateManual: () => undefined,
    onDeleteManual: () => undefined,
  });
}

function categorySelect(html: string): string {
  const match = html.match(new RegExp(`<select[^>]*aria-label="${de.manage.category}"[^>]*>[\\s\\S]*?<\\/select>`));
  assert.ok(match, "manual category select is missing");
  return match[0];
}

describe("manual asset category dropdown", () => {
  it("defaults new manual items to real estate and omits pillar 2", () => {
    const html = render(drawer());
    const select = categorySelect(html);
    assert.match(select, /<option[^>]*value="real_estate"[^>]*selected/);
    assert.doesNotMatch(select, /value="pillar2"/);
    assert.match(select, /value="other_asset"/);
    assert.match(select, /value="mortgage"/);
    assert.match(select, /value="debt"/);
  });

  it("keeps a stored legacy pillar 2 item visible and deletable", () => {
    const html = render(drawer([legacyPension()]));
    assert.match(html, /Legacy Pension/);
    assert.match(html, new RegExp(de.manage.categoryPillar2));
    assert.match(html, new RegExp(de.manage.deleteItem));
    const select = categorySelect(html);
    assert.doesNotMatch(select, /value="pillar2"/);
    assert.match(select, /<option[^>]*value="real_estate"[^>]*selected/);
  });
});
