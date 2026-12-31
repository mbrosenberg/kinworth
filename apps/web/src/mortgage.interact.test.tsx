import { renderClient, setNativeValue } from "./testRender";
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { act } from "react";

import { MortgageBoard } from "./components/MortgageBoard";
import { de } from "./i18n/de";
import {
  cashAccount,
  cashHeadline,
  emptyTotals,
  sampleCashflow,
  sampleDashboard,
  samplePerson,
  savingEntry,
} from "./testData";
import { FREE_ASSETS_ACCOUNT, type CashflowView, type Dashboard } from "./types";

describe("mortgage interactions", () => {
  it("remembers a typed price per person view and follows the maximum otherwise", async () => {
    const key = (scope: string) => `kinworth-mortgage-desired-price:${scope}`;
    const { host } = await renderClient(
      createElement(MortgageBoard, { dashboard: testDashboard(), cashflow: testCashflow() }),
    );
    Object.defineProperty(globalThis, "localStorage", { value: window.localStorage, configurable: true });
    const input = host.querySelector(`input[aria-label="${de.mortgage.desiredPrice}"]`) as HTMLInputElement | null;
    assert.ok(input);
    assert.equal(window.localStorage.getItem(key("all")), null);
    await act(async () => {
      setNativeValue(input, "750000");
    });
    assert.equal(window.localStorage.getItem(key("all")), "750000");
    assert.equal(window.localStorage.getItem(key("1")), null);
    await act(async () => {
      setNativeValue(input, "");
    });
    assert.equal(window.localStorage.getItem(key("all")), null);
  });

  it("says from when a price is possible and draws the way there", async () => {
    const cashflow = { ...testCashflow(), savings: [savingEntry(1, "etf_investments", "2000", 1)] };
    const { host } = await renderClient(createElement(MortgageBoard, { dashboard: testDashboard(), cashflow }));
    const input = host.querySelector(`input[type="text"][aria-label="${de.mortgage.desiredPrice}"]`) as HTMLInputElement;
    const slider = host.querySelector('input[type="range"]') as HTMLInputElement;
    const possible = () =>
      [...host.querySelectorAll("dt")].find((term) => term.textContent === de.mortgage.possibleFrom)?.nextSibling
        ?.textContent;
    await act(async () => {
      setNativeValue(input, "100000");
    });
    assert.equal(possible(), de.mortgage.possibleToday);
    await act(async () => {
      setNativeValue(slider, "1800000");
    });
    assert.equal(input.value, "1'800'000");
    assert.match(possible() ?? "", /^\p{L}+ 20\d\d$/u);
    assert.ok(host.querySelector(`svg[aria-label="${de.mortgage.pathTitle}"]`));
    await act(async () => {
      setNativeValue(input, "90000000");
    });
    assert.equal(possible(), de.mortgage.possibleNever.replace("{years}", "30"));
  });

  it("checks today's purchase price, toggles pension sources, and edits assumptions", async () => {
    const { host } = await renderClient(
      createElement(MortgageBoard, { dashboard: testDashboard(), cashflow: testCashflow() }),
    );
    const householdPrice = host.textContent ?? "";
    assert.match(householdPrice, new RegExp(de.mortgage.maxPriceToday));
    assert.match(householdPrice, new RegExp(de.mortgage.desiredTitle));
    assert.match(householdPrice, /Tragbar|Knapp tragbar|Nicht tragbar/);

    const pillar3a = host.querySelector(`button[aria-label="${de.mortgage.pillar3a}"]`);
    assert.ok(pillar3a);
    assert.equal(pillar3a.getAttribute("aria-checked"), "true");
    await act(async () => {
      (pillar3a as HTMLButtonElement).click();
    });
    assert.equal(pillar3a.getAttribute("aria-checked"), "false");

    const pledge = [...host.querySelectorAll("button")].find((button) => button.textContent === de.mortgage.pledge);
    assert.ok(pledge);
    await act(async () => {
      pledge.click();
    });
    assert.equal(pledge.getAttribute("aria-pressed"), "true");

    const reserve = [...host.querySelectorAll("label")].find((label) =>
      (label.textContent ?? "").includes(de.mortgage.liquidityReserve),
    );
    const reserveInput = reserve?.querySelector("input");
    assert.ok(reserveInput);
    assert.equal(reserveInput.value, "0");
    await act(async () => {
      setNativeValue(reserveInput, "10000");
    });
    assert.equal(reserveInput.value, "10000");
    assert.match(host.textContent ?? "", new RegExp(de.mortgage.reset));

    const marketRate = [...host.querySelectorAll("label")].find((label) =>
      (label.textContent ?? "").includes(de.mortgage.marketRate),
    );
    const input = marketRate?.querySelector("input");
    assert.ok(input);
    await act(async () => {
      setNativeValue(input, "2.1");
    });
    assert.match(host.textContent ?? "", new RegExp(de.mortgage.reset));

    const reset = [...host.querySelectorAll("button")].find((button) => button.textContent === de.mortgage.reset);
    assert.ok(reset);
    await act(async () => {
      reset.click();
    });
    assert.equal(
      [...host.querySelectorAll("button")].some((button) => button.textContent === de.mortgage.reset),
      false,
    );
  });
});

function testDashboard(): Dashboard {
  return sampleDashboard({
    headline: cashHeadline("180000"),
    accounts: [
      cashAccount(FREE_ASSETS_ACCOUNT, 1, "180000", "free_assets"),
      cashAccount("Cash B", 2, "90000", "free_assets"),
      cashAccount("Joint Cash", 3, "20000", "free_assets"),
      cashAccount("Pillar 3a A", 1, "35000", "pillar3a"),
      cashAccount("Pension A", 1, "70000", "pillar2"),
    ],
  });
}

function testCashflow(): CashflowView {
  return sampleCashflow({
    people: [
      samplePerson(1, "Person A", { annualGrossBase: "140000" }),
      samplePerson(2, "Person B", { annualGrossBase: "90000" }),
    ],
    householdIncl: { ...emptyTotals(), annualGrossIncome: "230000" },
  });
}

