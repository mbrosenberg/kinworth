import { renderClient } from "./testRender";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { act } from "react";

import { computePreviewCashflow } from "./cashflowPreview";
import { CashflowBoard } from "./components/CashflowBoard";
import { de } from "./i18n/de";
import type { FamilyMember } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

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

  it("counts taxes and savings without an exchange rate as zero", async () => {
    const entry = { currency: "GBP", frequency: "monthly", ownerId: 1, notes: null, updatedAt: "", splits: [] };
    const cashflow = computePreviewCashflow(
      members,
      [
        {
          memberId: 1,
          monthlyGross: "8000",
          monthlyNet: "6000",
          monthlyAllowance: "0",
          salaryMonths: 13,
          annualBonusGross: "0",
          annualBonusNet: "0",
          currency: "CHF",
          updatedAt: "2024-06-01T00:00:00Z",
        },
      ],
      [
        {
          id: 1,
          name: "Rent",
          category: "housing",
          amount: "1500",
          currency: "CHF",
          frequency: "monthly",
          ownerId: 1,
          notes: null,
          updatedAt: "",
        },
      ],
      "CHF",
      [{ ...entry, id: 1, name: "Reserve", category: "cash_reserves", amount: "400" }],
      undefined,
      undefined,
      [{ ...entry, id: 1, name: "Income tax", category: "taxes", amount: "700" }],
    );
    const { host } = await renderClient(createElement(CashflowBoard, { cashflow }));
    const cards = () => [...host.querySelectorAll("article")].map((card) => card.textContent);
    const row = (name: string) => {
      const cells = [...host.querySelectorAll("tr")].find((item) => item.textContent?.startsWith(name))?.cells;
      return [...(cells ?? [])].map((cell) => cell.textContent);
    };
    const pill = () => host.querySelector("section span")?.textContent;

    assert.deepEqual(cards(), [
      "EinnahmenCHF 6'000netto pro monatnach Steuern: CHF 6'000.00",
      "SteuernCHF 00.0% der Einnahmen",
      "AusgabenCHF 1'50025.0% der Einnahmen · 25.0% nach Steuern",
      "Sparen & RücklagenCHF 0k. A.",
    ]);
    assert.equal(pill(), "Frei verfügbar: CHF 4'500.00 (k. A.)");
    assert.deepEqual(row("Person A"), ["Person A", "6'000.00", "6'000.00100.0%", "0.00", "1'500.0025.0%", "0.00", "0.00", ""]);
    assert.deepEqual(row("Haushalt"), ["Haushalt", "6'000.00", "6'000.00100%", "0.000.0%", "1'500.00", "0.00", "4'500.00", ""]);
    await act(async () => {
      clickNamedButton(host, de.cashflow.periodYear).click();
    });
    assert.deepEqual(cards(), [
      "EinnahmenCHF 78'000netto pro jahrinkl. CHF 6'000.00 13. Lohn am Jahresende · nach Steuern: CHF 78'000.00",
      "SteuernCHF 00.0% der Einnahmen",
      "AusgabenCHF 18'00023.1% der Einnahmen · 23.1% nach Steuern",
      "Sparen & RücklagenCHF 00.0% der Einnahmen · 0.0% nach Steuern",
    ]);
    assert.equal(pill(), "Frei verfügbar: CHF 60'000.00 (76.9%)");
    assert.deepEqual(row("Person A"), [
      "Person A",
      "78'000.00+ CHF 6'000.00 am Jahresende",
      "78'000.00100.0%",
      "0.00",
      "18'000.0023.1%",
      "0.00",
      "0.00",
      "",
    ]);
    assert.deepEqual(row("Haushalt"), ["Haushalt", "78'000.00", "78'000.00100%", "0.000.0%", "18'000.00", "0.00", "60'000.00", ""]);
  });
});
