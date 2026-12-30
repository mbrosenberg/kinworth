/** Synthetic household used by the offline smoke suite. No real names, ISINs, or figures. */

export interface SeedResult {
  personA: number;
  personB: number;
  joint: number;
  depotAlpha: string;
  depotBeta: string;
  pillar2Account: string;
}

interface FamilyMember {
  id: number;
  name: string;
  kind: string;
}

interface CreatedAccount {
  key: string;
}

function isoDaysAgo(days: number): string {
  const date = new Date();
  date.setUTCDate(date.getUTCDate() - days);
  return date.toISOString().slice(0, 10);
}

function csv(rows: string[]): string {
  return [
    "date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name",
    ...rows,
  ].join("\n");
}

async function request<T>(baseURL: string, path: string, init?: RequestInit, cookie?: string): Promise<T> {
  const response = await fetch(`${baseURL}${path}`, {
    ...init,
    headers: {
      ...(init?.body ? { "Content-Type": "application/json" } : {}),
      ...(cookie ? { Cookie: cookie } : {}),
      ...init?.headers,
    },
  });
  if (!response.ok) {
    const detail = await response.text();
    throw new Error(`${init?.method ?? "GET"} ${path} failed: ${response.status} ${detail}`);
  }
  if (response.status === 204) {
    return undefined as T;
  }
  const text = await response.text();
  return (text.length > 0 ? JSON.parse(text) : null) as T;
}

/** Import a Person A / Person B household through the real HTTP API. */
export async function seedHousehold(baseURL: string, cookie?: string): Promise<SeedResult> {
  const call = <T>(path: string, init?: RequestInit) => request<T>(baseURL, path, init, cookie);
  const members = await call<FamilyMember[]>("/api/family-members");
  const personA = members.find((member) => member.name === "Person A")?.id;
  const personB = members.find((member) => member.name === "Person B")?.id;
  const joint = members.find((member) => member.kind === "joint")?.id;
  if (personA == null || personB == null || joint == null) {
    throw new Error("default family members are missing");
  }

  await call("/api/institutions", {
    method: "POST",
    body: JSON.stringify({ name: "Sample Broker" }),
  });

  const depotAlpha = await call<CreatedAccount>("/api/accounts", {
    method: "POST",
    body: JSON.stringify({
      name: "Depot Alpha",
      kind: "broker",
      category: "free_assets",
      ownerId: personA,
      institution: "Sample Broker",
    }),
  });
  const depotBeta = await call<CreatedAccount>("/api/accounts", {
    method: "POST",
    body: JSON.stringify({
      name: "Depot Beta",
      kind: "broker",
      category: "pillar3a",
      ownerId: personB,
      institution: "Sample Broker",
    }),
  });
  const pillar2Account = await call<CreatedAccount>("/api/accounts", {
    method: "POST",
    body: JSON.stringify({
      name: "Pension Alpha",
      kind: "cash",
      category: "pillar2",
      ownerId: personA,
      institution: "Sample Broker",
    }),
  });
  const cashAccount = await call<CreatedAccount>("/api/accounts", {
    method: "POST",
    body: JSON.stringify({
      name: "Cash Alpha",
      kind: "cash",
      category: "free_assets",
      ownerId: personA,
      institution: "Sample Broker",
    }),
  });

  const alphaCsv = csv([
    `${isoDaysAgo(420)},Buy,CHF,80.00,10,800.00,0,0,IE00SYNTH001,800.00,CHF,Sample Equity ETF`,
    `${isoDaysAgo(50)},Buy,CHF,90.00,5,450.00,0,0,IE00SYNTH001,450.00,CHF,Sample Equity ETF`,
    `${isoDaysAgo(8)},Buy,CHF,100.00,2,200.00,0,0,IE00SYNTH001,200.00,CHF,Sample Equity ETF`,
  ]);
  const betaCsv = csv([
    `${isoDaysAgo(400)},Buy,CHF,50.00,8,400.00,0,0,IE00SYNTH002,400.00,CHF,Sample Bond Fund`,
    `${isoDaysAgo(18)},Buy,CHF,55.00,2,110.00,0,0,IE00SYNTH002,110.00,CHF,Sample Bond Fund`,
  ]);

  await call("/api/import/csv", {
    method: "POST",
    body: JSON.stringify({ accountKey: depotAlpha.key, csv: alphaCsv, filename: "depot-alpha.csv" }),
  });
  await call("/api/import/csv", {
    method: "POST",
    body: JSON.stringify({ accountKey: depotBeta.key, csv: betaCsv, filename: "depot-beta.csv" }),
  });

  const today = isoDaysAgo(0);
  await call("/api/prices/manual", {
    method: "PUT",
    body: JSON.stringify({ isin: "IE00SYNTH001", date: today, price: "110.00", currency: "CHF" }),
  });
  await call("/api/prices/manual", {
    method: "PUT",
    body: JSON.stringify({ isin: "IE00SYNTH002", date: today, price: "60.00", currency: "CHF" }),
  });

  await call("/api/cash-balances", {
    method: "PUT",
    body: JSON.stringify({ accountKey: cashAccount.key, currency: "CHF", amount: "180000.75" }),
  });
  await call(`/api/accounts/${encodeURIComponent(pillar2Account.key)}/pillar2-entries/2026`, {
    method: "PUT",
    body: JSON.stringify({ valueChf: "45000.50" }),
  });

  await call(`/api/cashflow/incomes/${personA}`, {
    method: "PUT",
    body: JSON.stringify({
      monthlyGross: "8000",
      monthlyNet: "6400",
      monthlyAllowance: "180",
      salaryMonths: 13,
      annualBonusGross: "3000",
      annualBonusNet: "2400",
      currency: "CHF",
    }),
  });
  await call(`/api/cashflow/incomes/${personB}`, {
    method: "PUT",
    body: JSON.stringify({
      monthlyGross: "6000",
      monthlyNet: "4800",
      monthlyAllowance: "120",
      salaryMonths: 12,
      annualBonusGross: "1500",
      annualBonusNet: "1200",
      currency: "CHF",
    }),
  });
  await call("/api/cashflow/expenses", {
    method: "POST",
    body: JSON.stringify({
      name: "Household rent",
      category: "housing",
      amount: "1800",
      currency: "CHF",
      frequency: "monthly",
      ownerId: joint,
      notes: "shared lease",
    }),
  });
  await call("/api/cashflow/expenses", {
    method: "POST",
    body: JSON.stringify({
      name: "Transit pass",
      category: "mobility",
      amount: "860",
      currency: "CHF",
      frequency: "yearly",
      ownerId: personA,
      notes: "annual ticket",
    }),
  });
  await call("/api/cashflow/savings", {
    method: "POST",
    body: JSON.stringify({
      name: "ETF plan",
      category: "etf_investments",
      amount: "800",
      currency: "CHF",
      frequency: "monthly",
      ownerId: personA,
    }),
  });
  await call("/api/cashflow/savings", {
    method: "POST",
    body: JSON.stringify({
      name: "Holiday fund",
      category: "cash_reserves",
      amount: "600",
      currency: "CHF",
      frequency: "monthly",
      ownerId: personA,
      splits: [
        { memberId: personA, amount: "300" },
        { memberId: personB, amount: "300" },
      ],
    }),
  });

  return {
    personA,
    personB,
    joint,
    depotAlpha: depotAlpha.key,
    depotBeta: depotBeta.key,
    pillar2Account: pillar2Account.key,
  };
}
