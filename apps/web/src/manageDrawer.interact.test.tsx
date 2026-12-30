import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { act, createElement, type ComponentProps } from "react";
import { createRoot } from "react-dom/client";

import { ManageDrawer } from "./components/ManageDrawer";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { installTestDom } from "./installTestDom";
import { ThemeProvider } from "./theme";
import type { FamilyMember, ManualItemInput, ManualRow } from "./types";

async function renderClient(node: ReturnType<typeof createElement>) {
  installTestDom();
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => {
    root.render(createElement(ThemeProvider, null, createElement(I18nProvider, { initial: "de" }, node)));
  });
  return { host, root };
}

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

const legacy: ManualRow = {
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

const props: ComponentProps<typeof ManageDrawer> = {
  members,
  accounts: [],
  institutions: [],
  crypto: [],
  manuals: [legacy],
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
};

describe("legacy manual pillar 2 edits", () => {
  it("keeps pillar 2 selected while editing a stored item and saves that category", async () => {
    const updates: ManualItemInput[] = [];
    const { host } = await renderClient(
      createElement(ManageDrawer, {
        ...props,
        onUpdateManual: (_id, input) => {
          updates.push(input);
        },
      }),
    );

    const amount = [...host.querySelectorAll("input")].find((input) => input.value === "80");
    assert.ok(amount);
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
      setter?.call(amount, "90");
      amount.dispatchEvent(new window.Event("input", { bubbles: true }));
      amount.dispatchEvent(new window.Event("change", { bubbles: true }));
    });

    const save = [...host.querySelectorAll("button")].find((button) => button.textContent === de.manage.saveBalance);
    assert.ok(save);
    await act(async () => {
      save.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
    });
    assert.equal(updates.length, 1);
    assert.equal(updates[0]?.category, "pillar2");
    assert.equal(updates[0]?.name, "Legacy Pension");
    assert.equal(updates[0]?.amount, "90");
  });
});

describe("deleting a member", () => {
  it("asks first, holds the focus in the question, and gives it back", async () => {
    const deleted: number[] = [];
    const { host } = await renderClient(
      createElement(ManageDrawer, { ...props, onDeleteMember: (id: number) => void deleted.push(id) }),
    );
    const button = (label: string) =>
      [...host.querySelectorAll("button")].find((item) => item.textContent === label) as HTMLButtonElement;
    const click = (item: HTMLElement) =>
      act(async () => {
        item.focus();
        item.dispatchEvent(new window.MouseEvent("click", { bubbles: true }));
      });

    const remove = button(de.manage.deleteMember);
    await click(remove);
    const dialog = host.querySelector("[role='dialog']");
    assert.match(dialog?.textContent ?? "", /Person A/);
    assert.equal(document.activeElement, dialog);

    await click(button(de.hub.cancel));
    assert.deepEqual(deleted, []);
    assert.equal(document.activeElement, remove);

    await click(remove);
    await click(button(de.hub.confirmAction));
    assert.deepEqual(deleted, [1]);
  });
});
