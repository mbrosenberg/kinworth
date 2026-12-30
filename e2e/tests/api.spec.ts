import { expect, test } from "@playwright/test";

import { ensureApiSession } from "../auth";

test.describe("offline ledger API", () => {
  test("serves health, synthetic holdings, cash flow, and depot history", async ({ request }) => {
    await ensureApiSession(request);
    const health = await request.get("/api/health");
    expect(health.ok()).toBeTruthy();
    expect(await health.json()).toMatchObject({ ok: true, state: "unlocked", authenticated: true });

    const members = await request.get("/api/family-members");
    expect(members.ok()).toBeTruthy();
    const memberBody = (await members.json()) as Array<{ id: number; name: string; kind: string }>;
    expect(memberBody.map((member) => member.name)).toEqual(["Person A", "Person B", "Joint"]);

    const portfolio = await request.get("/api/portfolio");
    expect(portfolio.ok()).toBeTruthy();
    const dashboard = (await portfolio.json()) as {
      headline: { baseCurrency: string; marketValue: string | null };
      holdings: Array<{ isin: string }>;
    };
    expect(dashboard.headline.baseCurrency).toBe("CHF");
    expect(dashboard.headline.marketValue).toBeTruthy();
    const isins = dashboard.holdings.map((holding) => holding.isin);
    expect(isins).toContain("IE00SYNTH001");
    expect(isins).toContain("IE00SYNTH002");

    const cashflow = await request.get("/api/cashflow");
    expect(cashflow.ok()).toBeTruthy();
    const cashflowBody = (await cashflow.json()) as {
      householdBase: { monthlyNetIncome: string; annualNetIncome: string };
      householdIncl: { annualNetIncome: string };
      householdMonthly: { income: string };
      householdAnnual: { income: string };
      incomeMonthly: string;
      incomeAnnual: string;
      yearEndExtraBase: string;
      expenses: Array<{ name: string }>;
      savings: Array<{ name: string }>;
      allowanceMonthly: string;
      savingsMonthly: string;
      freeMonthly: string;
      expenseCategories: Array<{ slug: string }>;
      savingCategories: Array<{ slug: string }>;
      people: Array<{ kind: string; regularMonthlyIncome: string; thirteenthSalaryBase: string }>;
    };
    expect(Number(cashflowBody.householdBase.annualNetIncome)).toBe(
      Number(cashflowBody.householdBase.monthlyNetIncome) * 12,
    );
    expect(Number(cashflowBody.householdIncl.annualNetIncome)).toBeGreaterThan(
      Number(cashflowBody.householdBase.annualNetIncome),
    );
    expect(Number(cashflowBody.incomeMonthly)).toBe(Number(cashflowBody.householdMonthly.income));
    expect(Number(cashflowBody.incomeAnnual)).toBe(
      Number(cashflowBody.incomeMonthly) * 12 + Number(cashflowBody.yearEndExtraBase),
    );
    expect(Number(cashflowBody.householdAnnual.income)).toBe(Number(cashflowBody.incomeAnnual));
    expect(Number(cashflowBody.yearEndExtraBase)).toBeGreaterThan(0);
    expect(Number(cashflowBody.people[0]?.thirteenthSalaryBase)).toBeGreaterThan(0);
    expect(cashflowBody.expenses.map((expense) => expense.name)).toEqual(
      expect.arrayContaining(["Household rent", "Transit pass"]),
    );
    expect(cashflowBody.savings.map((saving) => saving.name)).toEqual(
      expect.arrayContaining(["ETF plan", "Holiday fund"]),
    );
    expect(Number(cashflowBody.allowanceMonthly)).toBe(300);
    expect(Number(cashflowBody.savingsMonthly)).toBeGreaterThan(0);
    expect(cashflowBody.expenseCategories.map((category) => category.slug)).toContain("housing");
    expect(cashflowBody.savingCategories.map((category) => category.slug)).toContain("etf_investments");
    expect(cashflowBody.people.every((person) => person.kind === "person")).toBeTruthy();

    const ownerA = memberBody.find((member) => member.name === "Person A")?.id;
    const ownerB = memberBody.find((member) => member.name === "Person B")?.id;
    const household = await request.get("/api/history/depots?range=MAX");
    const personA = await request.get(`/api/history/depots?range=MAX&ownerId=${ownerA}`);
    const personB = await request.get(`/api/history/depots?range=MAX&ownerId=${ownerB}`);
    expect(household.ok() && personA.ok() && personB.ok()).toBeTruthy();
    const householdBody = (await household.json()) as { summary: { marketValueChf: string }; points: unknown[] };
    const personABody = (await personA.json()) as { summary: { marketValueChf: string } };
    const personBBody = (await personB.json()) as { summary: { marketValueChf: string } };
    expect(householdBody.points.length).toBeGreaterThan(1);
    expect(Number(householdBody.summary.marketValueChf)).toBeCloseTo(
      Number(personABody.summary.marketValueChf) + Number(personBBody.summary.marketValueChf),
      2,
    );

    for (const range of ["1M", "3M", "6M", "YTD", "1Y", "MAX"]) {
      const response = await request.get(`/api/history/depots?range=${range}`);
      expect(response.ok()).toBeTruthy();
      const body = (await response.json()) as { range: string };
      expect(body.range).toBe(range);
    }
  });

  test("csv preview reports new rows without writing the ledger", async ({ request }) => {
    await ensureApiSession(request);
    const accountsResponse = await request.get("/api/accounts");
    expect(accountsResponse.ok()).toBeTruthy();
    const accounts = (await accountsResponse.json()) as Array<{ key: string; kind: string }>;
    const depot = accounts.find((account) => account.kind === "broker");
    expect(depot).toBeTruthy();

    const before = await request.get("/api/portfolio");
    const beforeBody = (await before.json()) as { holdings: Array<{ isin: string }> };

    const csv = [
      "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name",
      "2024-12-01,Buy,CHF,10,1,10,0,0,IE00SYNTH009,10,CHF,Sample Preview ETF",
    ].join("\n");
    const preview = await request.post("/api/import/preview", {
      data: { accountKey: depot!.key, csv, filename: "preview.csv" },
    });
    expect(preview.ok()).toBeTruthy();
    const previewBody = (await preview.json()) as {
      brokerProfile: string;
      newRows: number;
      duplicateRows: number;
      sampleNewRows: Array<{ isin: string | null }>;
    };
    expect(previewBody.brokerProfile).toBe("Kinworth CSV");
    expect(previewBody.newRows).toBe(1);
    expect(previewBody.duplicateRows).toBe(0);
    expect(previewBody.sampleNewRows[0]?.isin).toBe("IE00SYNTH009");

    const after = await request.get("/api/portfolio");
    const afterBody = (await after.json()) as { holdings: Array<{ isin: string }> };
    expect(afterBody.holdings.map((holding) => holding.isin)).toEqual(
      beforeBody.holdings.map((holding) => holding.isin),
    );
    expect(afterBody.holdings.some((holding) => holding.isin === "IE00SYNTH009")).toBeFalsy();
  });

  test("serves the CSV template", async ({ request }) => {
    const template = await request.get("/depot-template.csv");
    expect(await template.text()).toMatch(/^date,type,currency,/);
  });

  test("extends the wealth history back to the first purchase", async ({ request }) => {
    await ensureApiSession(request);
    interface Wealth {
      points: Array<{ snapshotDate: string; totalNetWorth: string; complete: boolean }>;
      gaps: Array<{ name: string | null; knownFrom: string }>;
    }
    const load = async () => (await (await request.get("/api/history/wealth")).json()) as Wealth;
    const before = await load();
    expect(before.points.length).toBeGreaterThan(400);
    // 10 shares bought at 80 CHF. The cash balance of today is not known that far back.
    expect(before.points[0]).toMatchObject({ totalNetWorth: "800", complete: false });
    expect(before.points.at(-1)?.complete).toBe(true);
    expect(before.gaps.map((gap) => gap.name)).toContain("Cash Alpha");

    const path = `/api/accounts/Cash%20Alpha/cash-history/CHF/${before.points[0].snapshotDate}`;
    expect((await request.put(path, { data: { amount: "1000" } })).ok()).toBeTruthy();
    const after = await load();
    expect(after.points[0].totalNetWorth).toBe("1800");
    expect(after.points.at(-1)?.totalNetWorth).toBe(before.points.at(-1)?.totalNetWorth);
    expect(after.gaps.map((gap) => gap.name)).not.toContain("Cash Alpha");
    expect((await request.delete(path)).ok()).toBeTruthy();
  });
});
