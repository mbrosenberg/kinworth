import "./installTestDom";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { createRoot } from "react-dom/client";
import { act } from "react";
import { installTestDom } from "./installTestDom";

import { computePreviewCashflow } from "./cashflowPreview";
import { CashflowBoard } from "./components/CashflowBoard";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { ThemeProvider } from "./theme";
import type { FamilyMember } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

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

function clickNamedButton(host: HTMLElement, label: string) {
  const button = [...host.querySelectorAll("button")].find((item) => item.textContent === label);
  assert.ok(button, `missing button ${label}`);
  return button;
}

describe("cash-flow month and year views", () => {
  it("keeps monthly take-home regular and adds year-end extras only in the year view", async () => {
    const cashflow = computePreviewCashflow(
      members,
      [
        {
          memberId: 1,
          monthlyGross: "8000",
          monthlyNet: "6000",
          monthlyAllowance: "200",
          salaryMonths: 13,
          annualBonusGross: "2000",
          annualBonusNet: "1500",
          currency: "CHF",
          updatedAt: "2024-06-01T00:00:00Z",
        },
        {
          memberId: 2,
          monthlyGross: "4000",
          monthlyNet: "3000",
          monthlyAllowance: "100",
          salaryMonths: 12,
          annualBonusGross: "1200",
          annualBonusNet: "1000",
          currency: "CHF",
          updatedAt: "2024-06-01T00:00:00Z",
        },
      ],
      [],
      "CHF",
    );
    const { host } = await renderClient(
      createElement(CashflowBoard, {
        cashflow,
        onEditExpense: () => undefined,
        onDeleteExpense: () => undefined,
      }),
    );

    assert.match(host.textContent ?? "", /9'300/);
    assert.match(host.textContent ?? "", /Spesen\/Mt/);
    assert.doesNotMatch(host.textContent ?? "", /Spesen\/Jahr/);
    assert.doesNotMatch(host.textContent ?? "", /am Jahresende/);
    assert.doesNotMatch(host.textContent ?? "", /13\. Lohn/);
    assert.doesNotMatch(host.textContent ?? "", /Bonus/);
    assert.equal(host.textContent?.includes(de.cashflow.periodYear), true);
    assert.doesNotMatch(host.textContent ?? "", /Basis/);
    assert.doesNotMatch(host.textContent ?? "", /Inkl\. 13\. & Bonus/);

    await act(async () => {
      clickNamedButton(host, de.cashflow.incomesTab).click();
    });
    assert.doesNotMatch(host.textContent ?? "", /am Jahresende/);
    assert.doesNotMatch(host.textContent ?? "", /13\. Lohn/);
    assert.doesNotMatch(host.textContent ?? "", /Bonus/);

    await act(async () => {
      clickNamedButton(host, de.cashflow.periodYear).click();
    });
    assert.match(host.textContent ?? "", /120'100/);
    assert.match(host.textContent ?? "", /Spesen\/Jahr/);
    assert.doesNotMatch(host.textContent ?? "", /Spesen\/Mt/);
    assert.match(host.textContent ?? "", /inkl\. CHF 8'500\.00 13\. Lohn & Bonus am Jahresende/);
    assert.match(host.textContent ?? "", /12× Lohn \+ Spesen \+ CHF 8'500\.00 am Jahresende/);
    assert.match(host.textContent ?? "", /\+ CHF 7'500\.00 am Jahresende/);
    assert.match(host.textContent ?? "", /\+ CHF 1'000\.00 am Jahresende/);
  });
});
