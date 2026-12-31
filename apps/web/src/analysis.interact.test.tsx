import { closeApp, fill, openApp, press, submit } from "./testApp";
import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";

import { de } from "./i18n/de";
import { createPreviewClient } from "./preview";
import type { AnalysisRange, InvestmentAnalysis } from "./types";

const text = () => document.body.textContent ?? "";
const save = () => submit(document.querySelector("form"));

describe("investment analysis", () => {
  afterEach(closeApp);

  /** Open the analysis page. Changes go to the demo, which keeps them. */
  async function open(patch: Partial<InvestmentAnalysis> = {}) {
    const requests: Array<{ request: string; body: any }> = [];
    const store = createPreviewClient();
    await openApp(async ({ method, path, query, body }) => {
      if (path === "/api/analysis") {
        const range = query.get("range") as AnalysisRange;
        requests.push({ request: `GET ${range}`, body: undefined });
        return { ...(await store.loadAnalysis(range, null)), ...patch };
      }
      if (method === "GET") {
        return undefined;
      }
      requests.push({ request: `${method} ${path}`, body });
      if (path === "/api/analysis/targets") {
        return store.saveAllocationTargets(body.targets);
      }
      if (path.startsWith("/api/analysis/securities/")) {
        await store.saveSecurityProfile(path.split("/").at(-1) ?? "", body);
        return new Response(null, { status: 204 });
      }
      return store.refreshDepotHistory(body);
    });
    await press(de.analysis.cardTitle);
    return requests;
  }

  it("shows the returns, and loads another period", async () => {
    const requests = await open();
    for (const expected of [de.analysis.depotReturn, "+4.6%", de.analysis.compareTitle, de.analysis.currencyTitle]) {
      assert.ok(text().includes(expected), expected);
    }
    await press(de.analysis.range3y);
    assert.equal(requests.at(-1)?.request, "GET 3Y");
    assert.ok(text().includes(de.analysis.perYear.replace("{percent}", "+8.4%")));
    assert.doesNotMatch(text(), /NaN|Infinity|undefined/);
  });

  it("has only the allocation without transactions", async () => {
    await open({ from: null, depotReturn: null, personalReturn: null, indexReturn: null, points: [] });
    assert.ok(text().includes(de.analysis.noTransactions));
    assert.ok(!text().includes(de.analysis.compareTitle));
    assert.ok(text().includes(de.analysis.allocationTitle));
  });

  it("loads the prices when the index is missing", async () => {
    const requests = await open({ indexReturn: null });
    assert.ok(text().includes(de.analysis.indexMissing));
    await press(de.depot.load);
    assert.ok(requests.some((item) => item.request === "POST /api/history/depots/refresh"));
  });

  it("saves targets only when they add up to 100 %", async () => {
    const requests = await open();
    await press(de.analysis.editTargets);
    const field = (label: string) => {
      const found = [...document.querySelectorAll("form label")].find((item) => item.textContent?.startsWith(label));
      return found?.querySelector("input") as HTMLInputElement;
    };
    await fill(field(de.analysis.classes.stocks_world), "85");
    await save();
    assert.ok(text().includes(de.analysis.targetsInvalid));
    assert.ok(!requests.some((item) => item.request.startsWith("PUT")));

    await fill(field(de.analysis.classes.crypto), "5");
    await save();
    const saved = requests.find((item) => item.request === "PUT /api/analysis/targets");
    assert.deepEqual(saved?.body, {
      targets: [
        { assetClass: "stocks_world", pct: "85" },
        { assetClass: "bonds", pct: "10" },
        { assetClass: "crypto", pct: "5" },
      ],
    });
    assert.ok(text().includes("Ziel 85.0%"));
    assert.equal(document.querySelector("form"), null);
  });

  it("confirms the class of each security with its fee", async () => {
    const requests = await open();
    assert.ok(text().includes(de.analysis.guessed.replace("{count}", "2")));
    await press(de.analysis.editProfiles);
    const inputs = () => [...document.querySelectorAll<HTMLInputElement>("fieldset input")];
    await fill(inputs()[0], "11");
    await save();
    assert.ok(text().includes(de.analysis.terInvalid));

    await fill(inputs()[0], "0.15");
    await save();
    const saved = requests.filter((item) => item.request.startsWith("PUT /api/analysis/securities/"));
    assert.equal(saved.length, 3);
    assert.equal(saved[0].body.terPct, "0.15");
    assert.ok(!text().includes(de.analysis.guessed.slice(0, 20)));
  });
});
