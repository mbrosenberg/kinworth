/** Synthetic books shared by the dashboard tests. Every call returns fresh objects. */

import { peoplePeriod, periodTotals, personFigures } from "./cashflowMath";
import {
  FREE_ASSETS_ACCOUNT,
  PILLAR_3A_ACCOUNT,
  type AccountSnapshot,
  type CashflowView,
  type Dashboard,
  type FamilyMember,
  type HoldingRow,
  type HouseholdTotals,
  type ManualRow,
  type PeriodTotals,
  type PersonCashflow,
  type PersonIncome,
  type RecurringExpenseView,
  type RecurringSavingView,
} from "./types";

/** Two people and the joint owner. */
export function sampleMembers(): FamilyMember[] {
  return [
    { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
    { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
    { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
  ];
}

/** An empty book, plus what a test sets. */
export function sampleDashboard({
  headline,
  ...overrides
}: Partial<Omit<Dashboard, "headline">> & { headline?: Partial<Dashboard["headline"]> } = {}): Dashboard {
  return {
    scope: null,
    headline: {
      cashBalanceChf: "0",
      investedCost: "0",
      cashPlusCost: "0",
      marketValue: "0",
      unrealizedPnl: "0",
      portfolioValue: "0",
      realizedPnl: "0",
      dividends: "0",
      interest: "0",
      buys: "0",
      sells: "0",
      transactionCount: 0,
      fxCount: 0,
      pricesComplete: true,
      figuresIncomplete: false,
      baseCurrency: "CHF",
      cashLines: [],
      cashTotalBase: "0",
      pricesAsOf: null,
      fxAsOf: null,
      missingFx: false,
      manualAssetsTotal: "0",
      liabilitiesTotal: "0",
      ...headline,
    },
    accounts: [],
    holdings: [],
    crypto: [],
    manuals: [],
    familyMembers: sampleMembers(),
    owners: [],
    unpricedOpenCount: 0,
    hasTransactions: false,
    ...overrides,
  };
}

/** Headline of a book that holds only cash. */
export function cashHeadline(amount: string): Partial<Dashboard["headline"]> {
  return { cashBalanceChf: amount, cashPlusCost: amount, portfolioValue: amount, cashTotalBase: amount };
}

/** An account of any kind. `marketValue` is null when it holds no investments. */
export function sampleAccount(
  key: string,
  kind: AccountSnapshot["kind"],
  category: string,
  ownerId: number,
  marketValue: string | null,
  cashTotalBase: string,
): AccountSnapshot {
  return {
    key,
    kind,
    name: key,
    cashBalanceChf: cashTotalBase,
    cashUpdatedAt: null,
    investedCost: marketValue,
    marketValue,
    unrealizedPnl: "0",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 0,
    pricesComplete: true,
    cashLines: [],
    cashTotalBase,
    ownerId,
    category,
  };
}

/** A cash account in francs. */
export function cashAccount(key: string, ownerId: number, amount: string, category: string): AccountSnapshot {
  return { ...sampleAccount(key, "cash", category, ownerId, null, amount), investedCost: "0" };
}

/** Pension money kept as a manual item. */
export function legacyPension(ownerId: number, amount: string): ManualRow {
  return {
    id: 1,
    name: "Legacy pension",
    category: "pillar2",
    isLiability: false,
    amount,
    currency: "CHF",
    ownerId,
    notes: null,
    amountBase: amount,
    signedBase: amount,
    missingFx: false,
    updatedAt: "2026-01-01T00:00:00Z",
  };
}

/** A priced security position in francs. */
export function sampleHolding(overrides: Partial<HoldingRow>): HoldingRow {
  return {
    accountKey: FREE_ASSETS_ACCOUNT,
    isin: "IE00SYNTH001",
    securityName: "Sample Equity ETF",
    shares: "2",
    costBasisChf: "50",
    costBasis: "50",
    realizedPnlChf: "0",
    realizedPnl: "0",
    dividendsChf: "0",
    dividends: "0",
    figuresIncomplete: false,
    closed: false,
    price: "27.5",
    priceCurrency: "CHF",
    priceAsOf: "2024-06-01",
    priceSource: "manual",
    marketValue: "55",
    unrealizedPnl: "5",
    missingPrice: false,
    missingFx: false,
    ownerId: 1,
    ...overrides,
  };
}

/** A depot of Person A and a pillar 3a depot of Person B, each with one position and some cash. */
export function brokerDashboard({
  headline,
  ...overrides
}: Parameters<typeof sampleDashboard>[0] = {}): Dashboard {
  const updatedAt = "2024-06-01T00:00:00Z";
  const francs = (amount: string) => [{ currency: "CHF", amount, amountBase: amount, updatedAt, missingFx: false }];
  return sampleDashboard({
    headline: {
      cashBalanceChf: "60",
      investedCost: "70",
      cashPlusCost: "130",
      marketValue: "80",
      unrealizedPnl: "10",
      portfolioValue: "140",
      buys: "70",
      transactionCount: 2,
      cashTotalBase: "60",
      pricesAsOf: "2024-06-01",
      fxAsOf: "2024-06-01",
      ...headline,
    },
    accounts: [
      {
        ...sampleAccount(FREE_ASSETS_ACCOUNT, "broker", "free_assets", 1, "55", "40"),
        name: "Sample Brokerage",
        cashUpdatedAt: updatedAt,
        investedCost: "50",
        unrealizedPnl: "5",
        transactionCount: 1,
        cashLines: francs("40"),
        institution: "Broker Beta",
      },
      {
        ...sampleAccount(PILLAR_3A_ACCOUNT, "broker", "pillar3a", 2, "25", "20"),
        name: "Sample Pillar 3a",
        cashUpdatedAt: updatedAt,
        investedCost: "20",
        unrealizedPnl: "5",
        transactionCount: 1,
        cashLines: francs("20"),
        institution: "Broker Beta",
      },
    ],
    holdings: [
      sampleHolding({}),
      sampleHolding({
        accountKey: PILLAR_3A_ACCOUNT,
        isin: "IE00SYNTH002",
        securityName: "Sample Bond ETF",
        shares: "1",
        costBasisChf: "20",
        costBasis: "20",
        price: "25",
        marketValue: "25",
        ownerId: 2,
      }),
    ],
    hasTransactions: true,
    ...overrides,
  });
}

/** Household totals of a book without income or expenses. */
export function emptyTotals(): HouseholdTotals {
  return {
    monthlyNetIncome: "0",
    monthlyExpenses: "0",
    monthlySurplus: "0",
    savingsRatePct: "0",
    annualGrossIncome: "0",
    annualNetIncome: "0",
    annualExpenses: "0",
    annualSavings: "0",
  };
}

/** Household totals of a regular income without a 13th salary or bonus. */
export function regularTotals(): HouseholdTotals {
  return {
    monthlyNetIncome: "9000",
    monthlyExpenses: "2550",
    monthlySurplus: "6450",
    savingsRatePct: "71.666666",
    annualGrossIncome: "129600",
    annualNetIncome: "108000",
    annualExpenses: "30600",
    annualSavings: "77400",
  };
}

/** One person's figures. Everything a test does not set is zero. */
export function samplePerson(memberId: number, name: string, overrides: Partial<PersonCashflow> = {}): PersonCashflow {
  const income: PersonIncome = {
    memberId,
    name,
    kind: "person",
    currency: "CHF",
    monthlyGross: "0",
    monthlyNet: "0",
    monthlyAllowance: "0",
    salaryMonths: 12,
    annualBonusGross: "0",
    annualBonusNet: "0",
    monthlyGrossBase: "0",
    monthlyNetBase: "0",
    monthlyAllowanceBase: "0",
    annualBonusGrossBase: "0",
    annualBonusNetBase: "0",
    annualGrossBase: "0",
    annualNetBase: "0",
    avgMonthlyNetBase: "0",
    deductionRatePct: "0",
    salaryNetMonthly: "0",
    allowanceMonthly: "0",
    totalIncomeMonthly: "0",
    regularMonthlyIncome: "0",
    thirteenthSalaryBase: "0",
    thirteenthSalaryGrossBase: "0",
    yearEndExtraBase: "0",
    missingFx: false,
    hasIncome: true,
    ...overrides,
  };
  return { ...personFigures(income, "0", "0", "0", null, null), ...overrides };
}

/** One person with twelve monthly salaries in francs. */
export function salariedPerson(
  memberId: number,
  name: string,
  monthlyNet: string,
  monthlyGross: string,
  overrides: Partial<PersonCashflow> = {},
): PersonCashflow {
  return samplePerson(memberId, name, {
    monthlyGross,
    monthlyNet,
    monthlyGrossBase: monthlyGross,
    monthlyNetBase: monthlyNet,
    annualGrossBase: String(Number(monthlyGross) * 12),
    annualNetBase: String(Number(monthlyNet) * 12),
    avgMonthlyNetBase: monthlyNet,
    deductionRatePct: "16.666666",
    salaryNetMonthly: monthlyNet,
    totalIncomeMonthly: monthlyNet,
    regularMonthlyIncome: monthlyNet,
    ...overrides,
  });
}

/** One monthly expense in francs. */
export function sampleExpense(
  id: number,
  name: string,
  category: string,
  monthlyBase: string,
  ownerId: number | null,
  notes: string | null = null,
): RecurringExpenseView {
  return {
    id,
    name,
    category,
    amount: monthlyBase,
    currency: "CHF",
    frequency: "monthly",
    ownerId,
    notes,
    monthlyNative: monthlyBase,
    annualNative: String(Number(monthlyBase) * 12),
    amountBase: monthlyBase,
    monthlyBase,
    annualBase: String(Number(monthlyBase) * 12),
    missingFx: false,
  };
}

/** A planned saving, owned by one member or split between several. */
export function savingEntry(
  id: number,
  category: string,
  monthlyBase: string,
  ownerId: number | null,
  shares: Record<number, string> = {},
): RecurringSavingView {
  return {
    ...sampleExpense(id, `Saving ${id}`, category, monthlyBase, ownerId),
    splits: Object.entries(shares).map(([memberId, amount]) => ({
      memberId: Number(memberId),
      amount,
      monthlyNative: amount,
      amountBase: amount,
      monthlyBase: amount,
    })),
  };
}

/** Figures of a period from its four totals. */
export function samplePeriod(income: string, taxes: string, expenses: string, savings: string): PeriodTotals {
  return periodTotals(income, expenses, savings, taxes, "0", "0", "0");
}

/** A cash-flow view without entries, plus what a test sets. */
export function sampleCashflow(overrides: Partial<CashflowView> = {}): CashflowView {
  const people = overrides.people ?? [];
  return {
    baseCurrency: "CHF",
    members: sampleMembers(),
    incomes: [],
    expenses: [],
    savings: [],
    taxes: [],
    people,
    householdBase: emptyTotals(),
    householdIncl: emptyTotals(),
    householdMonthly: samplePeriod("0", "0", "0", "0"),
    householdAnnual: samplePeriod("0", "0", "0", "0"),
    peopleMonthly: peoplePeriod(people, false),
    peopleAnnual: peoplePeriod(people, true),
    expenseCategories: [],
    savingCategories: [],
    taxCategories: [],
    expenseCategoryBreakdown: [],
    savingCategoryBreakdown: [],
    taxCategoryBreakdown: [],
    allowanceMonthly: "0",
    missingFx: false,
    ...overrides,
  };
}
