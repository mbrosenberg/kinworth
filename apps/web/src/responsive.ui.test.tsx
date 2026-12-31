import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";
import { createElement } from "react";

import { AccountDrawer } from "./components/AccountDrawer";
import { BottomNav } from "./components/BottomNav";
import { Drawer } from "./components/Drawer";
import { Header } from "./components/Header";
import { de } from "./i18n/de";
import { groupPillars, wealthTotals } from "./pillars";
import { brokerDashboard, sampleHolding, sampleMembers } from "./testData";
import { render } from "./testMarkup";
import type { Dashboard } from "./types";

function testDashboard(): Dashboard {
  return brokerDashboard({
    holdings: [sampleHolding({ shares: "5", price: "11" })],
    familyMembers: sampleMembers().filter((member) => member.kind === "person"),
    owners: [
      { ownerId: 1, name: "Person A", kind: "person", netWorth: "80", sharePct: "57.1" },
      { ownerId: 2, name: "Person B", kind: "person", netWorth: "40", sharePct: "28.6" },
      { ownerId: 3, name: "Joint", kind: "joint", netWorth: "20", sharePct: "14.3" },
    ],
  });
}

describe("responsive and theme chrome", () => {
  it("keeps the desktop tabs in the header and a compact theme toggle", () => {
    const html = render(
      createElement(Header, {
        view: "wealth",
        members: testDashboard().familyMembers,
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, /hidden rounded-full bg-sand p-1 md:flex/);
    assert.match(html, new RegExp(de.header.profile));
    assert.doesNotMatch(html, />CHF</);
    assert.doesNotMatch(html, />EN</);
    assert.doesNotMatch(html, />EUR</);
  });

  it("renders a mobile bottom bar for the four primary views", () => {
    const html = render(createElement(BottomNav, { view: "wealth", onView: () => undefined }));
    assert.match(html, /md:hidden/);
    assert.match(html, /safe-area-inset-bottom/);
    assert.match(html, /safe-area-inset-left/);
    assert.match(html, /safe-area-inset-right/);
    assert.match(html, /grid-cols-4/);
    assert.match(html, new RegExp(de.view.wealth));
    assert.match(html, new RegExp(de.view.cashflow));
    assert.match(html, new RegExp(de.view.mortgage));
    assert.match(html, new RegExp(de.view.planning));
    assert.doesNotMatch(html, new RegExp("Positionen"));
    assert.doesNotMatch(html, new RegExp("Verlauf"));
    assert.match(html, /aria-current="page"/);
    assert.match(html, /<svg /);
  });

  it("opens drawers as side overlay sheets with safe-area padding", () => {
    const html = render(
      createElement(Drawer, {
        title: "Sample drawer",
        open: true,
        onClose: () => undefined,
        children: createElement("p", null, "Body"),
      }),
    );
    assert.match(html, /justify-end/);
    assert.match(html, /h-\[100dvh\]/);
    assert.match(html, /overflow-y-auto/);
    assert.match(html, /safe-area-inset-top/);
    assert.match(html, /safe-area-inset-bottom/);
    assert.match(html, /safe-area-inset-left/);
    assert.match(html, /safe-area-inset-right/);
    assert.match(html, /min-h-11/);
    assert.match(html, /min-w-11/);
    assert.match(html, /drawer-sheet/);
    assert.doesNotMatch(html, /items-end/);
    assert.doesNotMatch(html, /rounded-t-\[22px\]/);
  });

  it("keeps the iPhone viewport covering the display cutout", () => {
    const html = readFileSync(join(import.meta.dirname, "..", "index.html"), "utf8");
    assert.match(html, /viewport-fit=cover/);
  });

  it("keeps the header clear of the top safe area", () => {
    const html = render(
      createElement(Header, {
        view: "wealth",
        members: testDashboard().familyMembers,
        personFilter: null,
        pendingRefresh: false,
        onView: () => undefined,
        onPersonFilter: () => undefined,
        onRefresh: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, /safe-area-inset-top/);
  });

  it("keeps compact account tap targets in a full-height drawer", () => {
    const dashboard = testDashboard();
    const totals = wealthTotals(dashboard);
    const groups = groupPillars(dashboard);
    const html = render(
      createElement(AccountDrawer, {
        dashboard,
        row: groups[0]!.investments[0]!,
        members: dashboard.familyMembers,
        totalWealth: totals.totalWealth,
        onClose: () => undefined,
        onOpenPosition: () => undefined,
        onManage: () => undefined,
      }),
    );
    assert.match(html, /min-h-11/);
    assert.match(html, /min-w-11/);
    assert.match(html, /h-\[100dvh\]/);
  });
});
