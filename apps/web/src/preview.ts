/**
 * Synthetic book used only when the page is opened during development without a server.
 * The HTTP server uses the SQLite ledger instead.
 */

import type { LedgerClient } from "./api";
import {
  computePreviewCashflow,
  type StoredExpense,
  type StoredIncome,
  type StoredSaving,
  type StoredTax,
} from "./cashflowPreview";
import { DEFAULT_EXPENSE_CATEGORIES, DEFAULT_SAVING_CATEGORIES, DEFAULT_TAX_CATEGORIES } from "./cashflowCategories";
import { normalizeAmount } from "./components/hubFormat";
import { addDecimal, divideDecimal, multiplyDecimal, negateDecimal, subtractDecimal } from "./decimal";
import { wealthTotals } from "./pillars";
import { filterDashboardForOwner } from "./portfolio";
import {
  FREE_ASSETS_ACCOUNT,
  PILLAR_3A_ACCOUNT,
  type AccountInput,
  type AccountKind,
  type AccountSnapshot,
  type AccountUpdate,
  type LedgerAccountView,
  type CashEntry,
  type CashLine,
  type CryptoHoldingView,
  type CryptoInput,
  type CryptoRow,
  type Dashboard,
  type DepotHistory,
  type DepotHistoryQuery,
  type Headline,
  type HoldingRow,
  type InstrumentTickerInput,
  type IsinAliasInput,
  type IsinAliasView,
  type ListingView,
  type FamilyMember,
  type MemberIncomeInput,
  type ManualItemInput,
  type ManualItemView,
  type ManualPriceInput,
  type ManualRow,
  type NetWorthSnapshot,
  type OwnerBreakdown,
  type PositionDetail,
  type PositionQuery,
  type RecurringExpenseInput,
  type RecurringSavingInput,
  type RecurringTaxInput,
  type CashflowCategory,
  type CashflowCategoryInput,
  type CashflowCategoryUpdate,
  type InstitutionView,
  type DeleteImpact,
  type Pillar2AnnualEntry,
  type AllocationTarget,
  type AnalysisRange,
  type InvestmentAnalysis,
  type SecurityProfileInput,
  type PensionPlan,
  type SavingGoal,
  type SavingGoalInput,
} from "./types";

interface Flows {
  dividendsChf: string;
  interestChf: string;
  buysChf: string;
  sellsChf: string;
  transactionCount: number;
  fxCount: number;
}

interface StoredCash {
  currency: string;
  amount: string;
  updatedAt: string;
}

interface StoredAccount {
  key: string;
  kind: AccountKind;
  name: string;
  ownerId: number;
  institution: string | null;
  institutionId: number | null;
  category: string;
}

interface StoredInstitution {
  id: number;
  name: string;
  sortOrder: number;
}

interface StoredManual {
  id: number;
  name: string;
  category: string;
  isLiability: boolean;
  amount: string;
  currency: string;
  ownerId: number;
  notes: string | null;
  institution: string | null;
  updatedAt: string;
}

interface StoredCrypto {
  id: number;
  symbol: string;
  name: string;
  quantity: string;
  avgBuyPrice: string | null;
  costCurrency: string | null;
  /** Key of the crypto wallet account that holds this coin. */
  accountKey: string;
  price: string | null;
  priceCurrency: string | null;
  priceAsOf: string | null;
  priceSource: string | null;
}

interface Book {
  accounts: StoredAccount[];
  cash: Record<string, StoredCash[]>;
  cashHistory: Record<string, CashEntry[]>;
  pillar2: Record<string, Pillar2AnnualEntry[]>;
  baseCurrency: string;
  flows: Record<string, Flows>;
  holdings: HoldingRow[];
  crypto: StoredCrypto[];
  hasTransactions: boolean;
  pricesAsOf: string | null;
  fxAsOf: string | null;
  nextCryptoId: number;
  listings: Record<string, ListingView>;
  aliases: IsinAliasView[];
  history: NetWorthSnapshot[];
  members: FamilyMember[];
  manuals: StoredManual[];
  nextManualId: number;
  nextMemberId: number;
  institutions: StoredInstitution[];
  nextInstitutionId: number;
  profiles: Record<string, SecurityProfileInput>;
  targets: AllocationTarget[];
  goals: SavingGoal[];
  nextGoalId: number;
  pensions: PensionPlan[];
  incomes: StoredIncome[];
  expenses: StoredExpense[];
  savings: StoredSaving[];
  taxes: StoredTax[];
  expenseCategories: CashflowCategory[];
  savingCategories: CashflowCategory[];
  taxCategories: CashflowCategory[];
  nextExpenseId: number;
  nextSavingId: number;
  nextTaxId: number;
}

/** Demo FX into CHF. Preview-only synthetic rates. */
const TO_CHF: Record<string, string> = {
  CHF: "1",
  EUR: "0.95",
  USD: "0.90",
};

const CRYPTO_NAMES: Record<string, string> = {
  BTC: "Bitcoin",
  ETH: "Ethereum",
  SOL: "Solana",
  ADA: "Cardano",
  XRP: "XRP",
};

export function createPreviewClient(): LedgerClient {
  let previewHorizonYears = 5;
  let previewHorizonPersisted = false;
  const book: Book = {
    baseCurrency: "CHF",
    members: [
      { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
      { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
      { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
    ],
    accounts: [
      {
        key: FREE_ASSETS_ACCOUNT,
        kind: "broker",
        name: "Sample Brokerage",
        ownerId: 1,
        institution: "Broker Beta",
        institutionId: 1,
        category: "free_assets",
      },
      {
        key: PILLAR_3A_ACCOUNT,
        kind: "broker",
        name: "Sample Pillar 3a",
        ownerId: 2,
        institution: "Broker Beta",
        institutionId: 1,
        category: "pillar3a",
      },
      {
        key: "Joint Savings",
        kind: "cash",
        name: "Joint Savings",
        ownerId: 3,
        institution: "Bank Alpha",
        institutionId: 2,
        category: "free_assets",
      },
      {
        key: "Spot Wallet",
        kind: "crypto",
        name: "Spot Wallet",
        ownerId: 1,
        institution: "Exchange Gamma",
        institutionId: 3,
        category: "free_assets",
      },
      {
        key: "Cold Wallet",
        kind: "crypto",
        name: "Cold Wallet",
        ownerId: 2,
        institution: "Exchange Gamma",
        institutionId: 3,
        category: "free_assets",
      },
    ],
    manuals: [
      {
        id: 1,
        name: "Sample Pension (Pillar 2)",
        category: "pillar2",
        isLiability: false,
        amount: "42000",
        currency: "CHF",
        ownerId: 1,
        notes: null,
        institution: "Bank Alpha",
        updatedAt: "2024-06-01T09:00:00Z",
      },
      {
        id: 2,
        name: "Sample Residence",
        category: "real_estate",
        isLiability: false,
        amount: "180000",
        currency: "CHF",
        ownerId: 3,
        notes: null,
        institution: null,
        updatedAt: "2024-06-01T09:00:00Z",
      },
      {
        id: 3,
        name: "Sample Mortgage",
        category: "mortgage",
        isLiability: true,
        amount: "95000",
        currency: "CHF",
        ownerId: 3,
        notes: null,
        institution: "Bank Alpha",
        updatedAt: "2024-06-01T09:00:00Z",
      },
    ],
    nextManualId: 4,
    nextMemberId: 4,
    institutions: [
      { id: 1, name: "Broker Beta", sortOrder: 1 },
      { id: 2, name: "Bank Alpha", sortOrder: 2 },
      { id: 3, name: "Exchange Gamma", sortOrder: 3 },
    ],
    nextInstitutionId: 4,
    profiles: { IE00SYNTH003: { assetClass: "stocks_world", terPct: "0.2" } },
    targets: [
      { assetClass: "stocks_world", pct: "20" },
      { assetClass: "bonds", pct: "10" },
      { assetClass: "crypto", pct: "70" },
    ],
    goals: [
      {
        id: 1,
        name: "Emergency fund",
        targetChf: "20000",
        monthlyChf: "400",
        dueMonth: null,
        accountKey: "Joint Savings",
        savedChf: "0",
        ownerId: 3,
      },
      {
        id: 2,
        name: "Journey",
        targetChf: "45000",
        monthlyChf: "600",
        dueMonth: `${new Date().getFullYear() + 3}-06`,
        accountKey: null,
        savedChf: "18000",
        ownerId: 3,
      },
    ],
    nextGoalId: 3,
    pensions: [
      {
        memberId: 1,
        birthYear: 1985,
        ahvMonthlyChf: "2400",
        fundMonthlyChf: "2100",
        buyInChf: "48000",
        pillar3aPayments: [{ year: 2025, amountChf: "7258" }],
      },
      {
        memberId: 2,
        birthYear: 1987,
        ahvMonthlyChf: "2100",
        fundMonthlyChf: "1400",
        buyInChf: null,
        pillar3aPayments: [{ year: 2025, amountChf: "5000" }],
      },
    ],
    incomes: [
      {
        memberId: 1,
        monthlyGross: "8500",
        monthlyNet: "6800",
        monthlyAllowance: "180",
        salaryMonths: 13,
        annualBonusGross: "4000",
        annualBonusNet: "3200",
        currency: "CHF",
        updatedAt: "2024-06-01T09:00:00Z",
      },
      {
        memberId: 2,
        monthlyGross: "6200",
        monthlyNet: "5100",
        monthlyAllowance: "120",
        salaryMonths: 13,
        annualBonusGross: "1500",
        annualBonusNet: "1200",
        currency: "CHF",
        updatedAt: "2024-06-01T09:00:00Z",
      },
    ],
    expenses: [
      expense(1, "Rent", "housing", "2400", "monthly", 3),
      expense(2, "Health Insurance", "health", "420", "monthly", 1),
      expense(3, "Health Insurance", "health", "380", "monthly", 2),
      expense(5, "Groceries", "groceries", "900", "monthly", 3),
      expense(6, "Transit Pass", "mobility", "860", "yearly", 1),
      expense(7, "Electricity", "utilities", "180", "monthly", 3),
      expense(8, "Streaming", "subscriptions", "29.90", "monthly", 3),
      expense(9, "Weekend outing", "leisure", "200", "monthly", 2),
    ],
    nextExpenseId: 10,
    savings: [
      saving(1, "ETF plan", "etf_investments", "800", "monthly", 1),
      saving(2, "Cash reserve", "cash_reserves", "400", "monthly", 2),
      {
        ...saving(3, "Holiday fund", "cash_reserves", "600", "monthly", 1),
        splits: [
          { memberId: 1, amount: "300" },
          { memberId: 2, amount: "300" },
        ],
      },
      saving(4, "Pillar 3a", "pillar_3a", "588", "monthly", 1),
    ],
    taxes: [saving(1, "Income tax", "taxes", "1800", "quarterly", 3)],
    expenseCategories: DEFAULT_EXPENSE_CATEGORIES.map((category) => ({ ...category })),
    savingCategories: DEFAULT_SAVING_CATEGORIES.map((category) => ({ ...category })),
    taxCategories: DEFAULT_TAX_CATEGORIES.map((category) => ({ ...category })),
    nextSavingId: 5,
    nextTaxId: 2,
    pillar2: {},
    cash: {
      [FREE_ASSETS_ACCOUNT]: [
        { currency: "CHF", amount: "1000", updatedAt: "2024-06-01T09:00:00Z" },
        { currency: "USD", amount: "40", updatedAt: "2024-06-01T09:05:00Z" },
      ],
      [PILLAR_3A_ACCOUNT]: [
        { currency: "CHF", amount: "250", updatedAt: "2024-06-02T09:00:00Z" },
        { currency: "EUR", amount: "15", updatedAt: "2024-06-02T09:10:00Z" },
      ],
      "Joint Savings": [
        { currency: "CHF", amount: "800", updatedAt: "2024-06-03T09:00:00Z" },
        { currency: "EUR", amount: "120", updatedAt: "2024-06-03T09:10:00Z" },
      ],
    },
    flows: {
      [FREE_ASSETS_ACCOUNT]: {
        dividendsChf: "0",
        interestChf: "0",
        buysChf: "120",
        sellsChf: "0",
        transactionCount: 2,
        fxCount: 1,
      },
      [PILLAR_3A_ACCOUNT]: {
        dividendsChf: "4",
        interestChf: "0.2",
        buysChf: "92.50",
        sellsChf: "0",
        transactionCount: 3,
        fxCount: 0,
      },
    },
    holdings: [
      holding({
        accountKey: FREE_ASSETS_ACCOUNT,
        isin: "IE00SYNTH002",
        securityName: "Sample Bond Fund",
        shares: "12",
        costBasisChf: "120",
        costBasis: "120",
        price: "10.5",
        priceCurrency: "CHF",
        priceAsOf: "2024-06-01",
        priceSource: "manual",
        marketValue: "126",
        unrealizedPnl: "6",
      }),
      holding({
        accountKey: PILLAR_3A_ACCOUNT,
        isin: "IE00SYNTH001",
        securityName: "Sample Equity ETF",
        shares: "10.00018338",
        costBasisChf: "92.50",
        costBasis: "92.50",
        dividendsChf: "4",
        dividends: "4",
        price: "11",
        priceCurrency: "USD",
        priceAsOf: "2024-06-01",
        priceSource: "manual",
        marketValue: "99.001834",
        unrealizedPnl: "6.501834",
      }),
      holding({
        accountKey: FREE_ASSETS_ACCOUNT,
        isin: "IE00SYNTH003",
        securityName: "Sample World ETF",
        shares: "5",
        costBasisChf: "50",
        costBasis: "50",
        price: "12",
        priceCurrency: "EUR",
        priceAsOf: "2024-06-01",
        priceSource: "manual",
        marketValue: "57",
        unrealizedPnl: "7",
      }),
    ],
    crypto: [
      {
        id: 1,
        symbol: "BTC",
        name: "Bitcoin",
        quantity: "0.12",
        avgBuyPrice: "48000",
        costCurrency: "USD",
        accountKey: "Spot Wallet",
        price: "62000",
        priceCurrency: "USD",
        priceAsOf: "2024-06-01",
        priceSource: "coingecko",
      },
      {
        id: 2,
        symbol: "ETH",
        name: "Ethereum",
        quantity: "1.5",
        avgBuyPrice: "2400",
        costCurrency: "USD",
        accountKey: "Cold Wallet",
        price: "3100",
        priceCurrency: "USD",
        priceAsOf: "2024-06-01",
        priceSource: "coingecko",
      },
    ],
    hasTransactions: true,
    pricesAsOf: "2024-06-01",
    fxAsOf: "2024-06-01",
    nextCryptoId: 3,
    listings: {
      IE00SYNTH001: listing("IE00SYNTH001", "SAMP", "SW", "USD"),
      IE00SYNTH002: listing("IE00SYNTH002", "BOND", "SW", "CHF"),
      IE00SYNTH003: listing("IE00SYNTH003", "WORLD", "SW", "EUR"),
    },
    aliases: [],
    history: [],
    cashHistory: {},
  };
  for (const [accountKey, lines] of Object.entries(book.cash)) {
    book.cashHistory[accountKey] = lines.map((line) => ({
      currency: line.currency,
      validFrom: line.updatedAt.slice(0, 10),
      amount: line.amount,
    }));
  }
  book.history = syntheticHistory(derive(book, null));

  return {
    async loadDashboard(scope) {
      return derive(book, scope);
    },
    async setAccountCash(accountKey, currency, amount) {
      return this.saveCashEntry(accountKey, { currency, validFrom: isoToday(), amount });
    },
    async saveCashEntry(accountKey, entry) {
      ensureCashAccount(book, accountKey);
      if (book.accounts.some((account) => account.key === accountKey && account.kind === "crypto")) {
        throw { code: "invalid_account", detail: "" };
      }
      const code = entry.currency.trim().toUpperCase();
      if (!/^[A-Z]{3}$/.test(code)) {
        throw { code: "invalid_currency", detail: "" };
      }
      const parsed = parseAmount(entry.amount);
      if (parsed === null) {
        throw { code: "invalid_amount", detail: "" };
      }
      if (entry.validFrom > isoToday() || entry.validFrom < "1970-01-01") {
        throw { code: "invalid_balance_date", detail: "" };
      }
      const rows = (book.cashHistory[accountKey] ?? []).filter(
        (row) => row.currency !== code || row.validFrom !== entry.validFrom,
      );
      rows.push({ currency: code, validFrom: entry.validFrom, amount: parsed });
      setCashHistory(book, accountKey, rows, code);
      return { accountKey, currency: code, amount: parsed, updatedAt: timestampNow() };
    },
    async deleteCashEntry(accountKey, currency, validFrom) {
      const rows = book.cashHistory[accountKey] ?? [];
      const kept = rows.filter((row) => row.currency !== currency || row.validFrom !== validFrom);
      if (kept.length === rows.length) {
        throw { code: "unknown_cash_entry", detail: "" };
      }
      setCashHistory(book, accountKey, kept, currency);
    },
    async createAccount(input: AccountInput) {
      const name = input.name.trim();
      if (!name) {
        throw { code: "invalid_account", detail: "" };
      }
      const kind: AccountKind = input.kind === "cash" || input.kind === "crypto" ? input.kind : "broker";
      let key = name;
      let suffix = 2;
      while (book.accounts.some((account) => account.key === key)) {
        key = `${name} (${suffix})`;
        suffix += 1;
      }
      const category = previewPillar(kind, input.category);
      const linked = ensurePreviewInstitution(book, input.institution);
      const created: StoredAccount = {
        key,
        kind,
        name,
        ownerId: input.ownerId ?? jointId(book),
        institution: linked?.name ?? null,
        institutionId: linked?.id ?? null,
        category,
      };
      book.accounts.push(created);
      if (kind === "cash") {
        book.cash[key] = [];
      }
      return toLedgerAccount(created);
    },
    async deleteAccount(accountKey: string) {
      return deletePreviewAccount(book, accountKey, true);
    },
    async previewAccountDelete(accountKey: string) {
      return deletePreviewAccount(book, accountKey, false);
    },
    async upsertPillar2Entry(accountKey: string, year: number, valueChf: string) {
      const account = book.accounts.find((item) => item.key === accountKey);
      if (!account) {
        throw { code: "unknown_account", detail: "" };
      }
      if (account.category !== "pillar2" || account.kind !== "cash") {
        throw { code: "invalid_account", detail: "" };
      }
      if (!Number.isInteger(year) || year < 1970 || year > 2100) {
        throw { code: "invalid_pillar2", detail: "" };
      }
      const amount = Number(valueChf);
      if (!Number.isFinite(amount) || amount < 0) {
        throw { code: "invalid_pillar2", detail: "" };
      }
      const entry = { year, valueChf, updatedAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z") };
      const rows = (book.pillar2[accountKey] ?? []).filter((item) => item.year !== year);
      rows.push(entry);
      book.pillar2[accountKey] = rows;
      return entry;
    },
    async deletePillar2Entry(accountKey: string, year: number) {
      const rows = book.pillar2[accountKey] ?? [];
      if (!rows.some((item) => item.year === year)) {
        throw { code: "unknown_pillar2_entry", detail: "" };
      }
      book.pillar2[accountKey] = rows.filter((item) => item.year !== year);
    },
    async createInstitution(name: string) {
      const trimmed = name.trim();
      if (!trimmed) {
        throw { code: "invalid_institution", detail: "" };
      }
      if (book.institutions.some((item) => item.name === trimmed)) {
        throw { code: "duplicate_institution", detail: "" };
      }
      const created = { id: book.nextInstitutionId, name: trimmed, sortOrder: book.nextInstitutionId };
      book.nextInstitutionId += 1;
      book.institutions.push(created);
      return toInstitutionView(created);
    },
    async renameInstitution(id: number, name: string) {
      const institution = book.institutions.find((item) => item.id === id);
      if (!institution) {
        throw { code: "unknown_institution", detail: "" };
      }
      const trimmed = name.trim();
      if (!trimmed) {
        throw { code: "invalid_institution", detail: "" };
      }
      const previous = institution.name;
      institution.name = trimmed;
      for (const account of book.accounts) {
        if (account.institutionId === id || account.institution === previous) {
          account.institution = trimmed;
          account.institutionId = id;
        }
      }
      return toInstitutionView(institution);
    },
    async deleteInstitution(id: number) {
      return deletePreviewInstitution(book, id, true);
    },
    async previewInstitutionDelete(id: number) {
      return deletePreviewInstitution(book, id, false);
    },
    async updateAccount(accountKey: string, input: AccountUpdate) {
      const account = book.accounts.find((item) => item.key === accountKey);
      if (!account) {
        throw { code: "unknown_account", detail: "" };
      }
      const nextName = (input.displayName ?? input.name)?.trim();
      if (nextName) {
        account.name = nextName;
      }
      if (input.category) {
        account.category = previewPillar(account.kind, input.category);
      }
      if (input.ownerId) {
        account.ownerId = input.ownerId;
      }
      if (input.institution !== undefined && input.institution !== null) {
        const linked = ensurePreviewInstitution(book, input.institution);
        account.institution = linked?.name ?? null;
        account.institutionId = linked?.id ?? null;
      }
      return toLedgerAccount(account);
    },
    async createCrypto(input) {
      const created = storeCrypto(book, book.nextCryptoId, input);
      book.nextCryptoId += 1;
      book.crypto.push(created);
      return toHoldingView(book, created);
    },
    async updateCrypto(id, input) {
      const index = book.crypto.findIndex((row) => row.id === id);
      if (index < 0) {
        throw { code: "unknown_crypto", detail: "" };
      }
      const previous = book.crypto[index];
      book.crypto[index] = {
        ...storeCrypto(book, id, input),
        price: previous.price,
        priceCurrency: previous.priceCurrency,
        priceAsOf: previous.priceAsOf,
        priceSource: previous.priceSource,
      };
      return toHoldingView(book, book.crypto[index]);
    },
    async deleteCrypto(id) {
      book.crypto = book.crypto.filter((row) => row.id !== id);
    },
    async setCryptoPrice(symbol, price, currency, date) {
      const parsed = parseAmount(price);
      if (parsed === null) {
        throw { code: "invalid_amount", detail: "" };
      }
      for (const row of book.crypto) {
        if (row.symbol === symbol.trim().toUpperCase()) {
          row.price = parsed;
          row.priceCurrency = currency.trim().toUpperCase();
          row.priceAsOf = date;
          row.priceSource = "manual";
        }
      }
      rememberSnapshot(book);
    },
    async getPositionDetail(query) {
      return previewDetail(book, query);
    },
    async listDepotHistory(query) {
      return previewDepotHistory(query);
    },
    async refreshDepotHistory(query) {
      return previewDepotHistory(query);
    },
    async listHistory(ownerId) {
      if (ownerId == null) {
        return mergePreviewPillar2History(book, book.history.filter((point) => point.baseCurrency === book.baseCurrency), null);
      }
      try {
        return syntheticHistory(filterDashboardForOwner(derive(book, null), ownerId)).map((point) => ({
          ...point,
          ownerId,
        }));
      } catch {
        return [];
      }
    },
    async listWealthHistory(ownerId) {
      const points = await this.listHistory(ownerId);
      const knownFrom = book.history[0]?.snapshotDate ?? isoToday();
      const gaps = book.accounts
        .filter((account) => account.kind === "cash" && account.category !== "pillar2")
        .filter((account) => ownerId == null || account.ownerId === ownerId)
        .map((account) => ({ kind: "account" as const, accountKey: account.key, name: account.name, knownFrom }));
      return {
        points: [...points]
          .sort((left, right) => left.snapshotDate.localeCompare(right.snapshotDate))
          .map((point) => ({ ...point, complete: point.snapshotDate >= knownFrom })),
        gaps: points.some((point) => point.snapshotDate < knownFrom) ? gaps : [],
      };
    },
    async recordSnapshot(options) {
      const point = snapshotFromDashboard(derive(book, null));
      if (options?.monthlyCheckin) {
        point.isMonthlyCheckin = true;
        point.checkinNote = options.note ?? null;
        point.source = "manual";
      }
      book.history = upsertHistory(book.history, point);
      return point;
    },
    async historyStatus() {
      const last = book.history.at(-1);
      return {
        autoSnapshotEnabled: true,
        scheduleTime: "22:30",
        scheduleTimezone: "Europe/Zurich",
        lastSnapshotDate: last?.snapshotDate ?? null,
        lastSnapshotAt: last?.recordedAt ?? null,
        lastImportAt: last?.recordedAt ?? null,
      };
    },
    async importHistory(csv) {
      const lines = csv.trim().split(/\r?\n/).slice(1).filter((line) => line.trim().length > 0);
      return { imported: lines.length, skipped: 0 };
    },
    async setInstrumentTicker(input: InstrumentTickerInput) {
      const isin = input.isin.trim().toUpperCase();
      const symbol = input.symbol.trim();
      if (!symbol) {
        throw { code: "database", detail: "" };
      }
      const previous = book.listings[isin];
      const saved = listing(
        isin,
        symbol,
        input.exchange?.trim() || previous?.exchange || "SW",
        (input.currency?.trim() || previous?.currency || "CHF").toUpperCase(),
      );
      book.listings[isin] = saved;
      return saved;
    },
    async listIsinAliases() {
      return [...book.aliases];
    },
    async upsertIsinAlias(input: IsinAliasInput) {
      const fromIsin = input.fromIsin.trim().toUpperCase();
      const toIsin = input.toIsin.trim().toUpperCase();
      if (!/^[A-Z0-9]{12}$/.test(fromIsin) || !/^[A-Z0-9]{12}$/.test(toIsin) || fromIsin === toIsin) {
        throw { code: "invalid_isin_alias", detail: "" };
      }
      const saved: IsinAliasView = {
        fromIsin,
        toIsin,
        note: input.note?.trim() ? input.note.trim() : null,
        createdAt: new Date().toISOString(),
      };
      book.aliases = [...book.aliases.filter((alias) => alias.fromIsin !== fromIsin), saved];
      mergePreviewHoldings(book, fromIsin, toIsin);
      rememberSnapshot(book);
      return saved;
    },
    async deleteIsinAlias(fromIsin) {
      const key = fromIsin.trim().toUpperCase();
      const next = book.aliases.filter((alias) => alias.fromIsin !== key);
      if (next.length === book.aliases.length) {
        throw { code: "unknown_isin_alias", detail: "" };
      }
      book.aliases = next;
    },
    async setManualPrice(input: ManualPriceInput) {
      const parsed = parseAmount(input.price);
      if (parsed === null) {
        throw { code: "invalid_amount", detail: "" };
      }
      const currency = input.currency.trim().toUpperCase();
      if (input.symbol) {
        await this.setCryptoPrice(input.symbol, parsed, currency, input.date);
        return;
      }
      const isin = input.isin?.trim().toUpperCase();
      if (!isin) {
        throw { code: "database", detail: "" };
      }
      for (const row of book.holdings) {
        if (row.isin === isin) {
          row.price = parsed;
          row.priceCurrency = currency;
          row.priceAsOf = input.date;
          row.priceSource = "manual";
          const native = multiplyDecimal(row.shares, parsed);
          row.marketValue = convertCash(native, currency, "CHF");
          row.missingPrice = false;
        }
      }
      rememberSnapshot(book);
    },
    async clearManualPrice(target) {
      // The preview book has no cached automatic quotes to fall back to.
      const symbol = target.symbol?.trim().toUpperCase();
      const isin = target.isin?.trim().toUpperCase();
      if (symbol) {
        for (const row of book.crypto) {
          if (row.symbol === symbol && row.priceSource === "manual") {
            row.price = null;
            row.priceCurrency = null;
            row.priceAsOf = null;
            row.priceSource = null;
          }
        }
      } else if (isin) {
        for (const row of book.holdings) {
          if (row.isin === isin && row.priceSource === "manual") {
            row.price = null;
            row.priceCurrency = null;
            row.priceAsOf = null;
            row.priceSource = null;
            row.marketValue = null;
            row.missingPrice = true;
          }
        }
      } else {
        throw { code: "invalid_isin", detail: "" };
      }
    },
    async refreshPrices() {
      book.pricesAsOf = "2024-06-01";
      book.fxAsOf = "2024-06-01";
      const point = snapshotFromDashboard(derive(book, null));
      book.history = upsertHistory(book.history, point);
      return {
        listingsResolved: 0,
        pricesUpdated: 0,
        pricesSkipped: 2,
        pricesFailed: 0,
        cryptoUpdated: 2,
        cryptoSkipped: 0,
        cryptoFailed: 0,
        fxUpdated: 2,
        fxFailed: 0,
        pricesAsOf: book.pricesAsOf,
        fxAsOf: book.fxAsOf,
        failedPrices: [],
        failedCrypto: [],
        fxOk: true,
        fxError: null,
      };
    },
    async createFamilyMember(name) {
      const label = name.trim();
      if (!label) {
        throw { code: "invalid_member", detail: "" };
      }
      if (book.members.some((member) => member.name === label)) {
        throw { code: "duplicate_member", detail: "" };
      }
      const created = { id: book.nextMemberId, name: label, kind: "person", sortOrder: book.nextMemberId };
      book.nextMemberId += 1;
      book.members.push(created);
      return created;
    },
    async renameFamilyMember(id, name) {
      const member = book.members.find((item) => item.id === id);
      if (!member) {
        throw { code: "unknown_member", detail: "" };
      }
      const label = name.trim();
      if (!label) {
        throw { code: "invalid_member", detail: "" };
      }
      member.name = label;
      return member;
    },
    async deleteFamilyMember(id) {
      const member = book.members.find((item) => item.id === id);
      if (!member) {
        throw { code: "unknown_member", detail: "" };
      }
      if (member.kind === "joint" || book.members.filter((item) => item.kind === "person").length <= 1) {
        throw { code: "protected_member", detail: "" };
      }
      const joint = jointId(book);
      book.members = book.members.filter((item) => item.id !== id);
      for (const account of book.accounts) {
        if (account.ownerId === id) {
          account.ownerId = joint;
        }
      }
      for (const item of book.manuals) {
        if (item.ownerId === id) {
          item.ownerId = joint;
        }
      }
      book.pensions = book.pensions.filter((plan) => plan.memberId !== id);
      for (const goal of book.goals) {
        if (goal.ownerId === id) {
          goal.ownerId = joint;
        }
      }
      book.incomes = book.incomes.filter((income) => income.memberId !== id);
      for (const item of book.expenses) {
        if (item.ownerId === id) {
          item.ownerId = joint;
        }
      }
    },
    async createManualItem(input) {
      const created = storeManual(book, book.nextManualId, input);
      book.nextManualId += 1;
      book.manuals.push(created);
      rememberSnapshot(book);
      return toManualView(created);
    },
    async updateManualItem(id, input) {
      const index = book.manuals.findIndex((item) => item.id === id);
      if (index < 0) {
        throw { code: "unknown_manual", detail: "" };
      }
      book.manuals[index] = storeManual(book, id, input);
      rememberSnapshot(book);
      return toManualView(book.manuals[index]);
    },
    async deleteManualItem(id) {
      book.manuals = book.manuals.filter((item) => item.id !== id);
      rememberSnapshot(book);
    },
    async loadCashflow() {
      return previewCashflow(book);
    },
    async upsertMemberIncome(memberId, input: MemberIncomeInput) {
      const member = book.members.find((item) => item.id === memberId);
      if (!member) {
        throw { code: "unknown_member", detail: "" };
      }
      if (member.kind !== "person") {
        throw { code: "joint_income", detail: "" };
      }
      if (input.salaryMonths !== 12 && input.salaryMonths !== 13) {
        throw { code: "invalid_salary_months", detail: "" };
      }
      const monthlyGross = parseAmount(input.monthlyGross);
      const monthlyNet = parseAmount(input.monthlyNet);
      const monthlyAllowance = parseAmount(input.monthlyAllowance ?? "0") ?? "0";
      const annualBonusGross = parseAmount(input.annualBonusGross ?? "0") ?? "0";
      const annualBonusNet = parseAmount(input.annualBonusNet ?? "0") ?? "0";
      const currency = (input.currency ?? "CHF").trim().toUpperCase();
      if (monthlyGross === null || monthlyNet === null || monthlyGross.startsWith("-") || monthlyNet.startsWith("-")) {
        throw { code: "invalid_amount", detail: "" };
      }
      if (!/^[A-Z]{3}$/.test(currency)) {
        throw { code: "invalid_currency", detail: "" };
      }
      const saved: StoredIncome = {
        memberId,
        monthlyGross,
        monthlyNet,
        monthlyAllowance,
        salaryMonths: input.salaryMonths,
        annualBonusGross,
        annualBonusNet,
        currency,
        updatedAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
      };
      book.incomes = [...book.incomes.filter((income) => income.memberId !== memberId), saved];
      return {
        memberId: saved.memberId,
        monthlyGross: saved.monthlyGross,
        monthlyNet: saved.monthlyNet,
        monthlyAllowance: saved.monthlyAllowance,
        salaryMonths: saved.salaryMonths,
        annualBonusGross: saved.annualBonusGross,
        annualBonusNet: saved.annualBonusNet,
        currency: saved.currency,
        updatedAt: saved.updatedAt,
      };
    },
    async createExpense(input: RecurringExpenseInput) {
      const stored = storeExpense(book, book.nextExpenseId, input);
      book.nextExpenseId += 1;
      book.expenses.push(stored);
      const view = previewCashflow(book);
      const created = view.expenses.find((row) => row.id === stored.id);
      if (!created) {
        throw { code: "unknown_expense", detail: "" };
      }
      return created;
    },
    async updateExpense(id, input: RecurringExpenseInput) {
      const index = book.expenses.findIndex((item) => item.id === id);
      if (index < 0) {
        throw { code: "unknown_expense", detail: "" };
      }
      book.expenses[index] = storeExpense(book, id, input);
      const view = previewCashflow(book);
      const updated = view.expenses.find((row) => row.id === id);
      if (!updated) {
        throw { code: "unknown_expense", detail: "" };
      }
      return updated;
    },
    async deleteExpense(id) {
      const next = book.expenses.filter((item) => item.id !== id);
      if (next.length === book.expenses.length) {
        throw { code: "unknown_expense", detail: "" };
      }
      book.expenses = next;
    },
    async createCashflowCategory(input: CashflowCategoryInput) {
      const name = input.name.trim();
      if (!name) {
        throw { code: "invalid_cashflow_category", detail: "" };
      }
      const slugBase = name.toLowerCase().replace(/[^a-z0-9]+/g, "_").replace(/^_|_$/g, "") || "category";
      let slug = slugBase;
      let suffix = 2;
      const taken = [...book.expenseCategories, ...book.savingCategories, ...book.taxCategories];
      while (taken.some((category) => category.slug === slug)) {
        slug = `${slugBase}_${suffix}`;
        suffix += 1;
      }
      const created: CashflowCategory = {
        slug,
        kind: input.kind,
        name,
        color: input.color,
        isDefault: false,
        sortOrder: 100,
        createdAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
      };
      if (input.kind === "saving") {
        book.savingCategories = [...book.savingCategories, created];
      } else if (input.kind === "tax") {
        book.taxCategories = [...book.taxCategories, created];
      } else {
        book.expenseCategories = [...book.expenseCategories, created];
      }
      return created;
    },
    async updateCashflowCategory(slug: string, input: CashflowCategoryUpdate) {
      const list = [...book.expenseCategories, ...book.savingCategories, ...book.taxCategories];
      const current = list.find((category) => category.slug === slug);
      if (!current) {
        throw { code: "unknown_cashflow_category", detail: "" };
      }
      if (current.isDefault) {
        throw { code: "protected_cashflow_category", detail: "" };
      }
      current.name = input.name.trim();
      current.color = input.color;
      return current;
    },
    async deleteCashflowCategory(slug: string, reassignTo?: string) {
      const expense = book.expenseCategories.find((category) => category.slug === slug);
      const saving = book.savingCategories.find((category) => category.slug === slug);
      const tax = book.taxCategories.find((category) => category.slug === slug);
      const current = expense ?? saving ?? tax;
      if (!current) {
        throw { code: "unknown_cashflow_category", detail: "" };
      }
      if (current.isDefault) {
        throw { code: "protected_cashflow_category", detail: "" };
      }
      const target =
        reassignTo ?? (current.kind === "saving" ? "other_saving" : current.kind === "tax" ? "taxes" : "other");
      if (current.kind === "saving") {
        book.savingCategories = book.savingCategories.filter((category) => category.slug !== slug);
        book.savings = book.savings.map((row) => (row.category === slug ? { ...row, category: target } : row));
      } else if (current.kind === "tax") {
        book.taxCategories = book.taxCategories.filter((category) => category.slug !== slug);
        book.taxes = book.taxes.map((row) => (row.category === slug ? { ...row, category: target } : row));
      } else {
        book.expenseCategories = book.expenseCategories.filter((category) => category.slug !== slug);
        book.expenses = book.expenses.map((row) => (row.category === slug ? { ...row, category: target } : row));
      }
    },
    async createSaving(input: RecurringSavingInput) {
      const stored = storeSaving(book, book.nextSavingId, input);
      book.nextSavingId += 1;
      book.savings.push(stored);
      const view = previewCashflow(book);
      const created = view.savings?.find((row) => row.id === stored.id);
      if (!created) {
        throw { code: "unknown_saving", detail: "" };
      }
      return created;
    },
    async updateSaving(id, input: RecurringSavingInput) {
      const index = book.savings.findIndex((item) => item.id === id);
      if (index < 0) {
        throw { code: "unknown_saving", detail: "" };
      }
      book.savings[index] = storeSaving(book, id, input);
      const view = previewCashflow(book);
      const updated = view.savings?.find((row) => row.id === id);
      if (!updated) {
        throw { code: "unknown_saving", detail: "" };
      }
      return updated;
    },
    async deleteSaving(id) {
      const next = book.savings.filter((item) => item.id !== id);
      if (next.length === book.savings.length) {
        throw { code: "unknown_saving", detail: "" };
      }
      book.savings = next;
    },
    async createTax(input: RecurringTaxInput) {
      const stored = storeTax(book, book.nextTaxId, input);
      book.nextTaxId += 1;
      book.taxes.push(stored);
      const view = previewCashflow(book);
      const created = view.taxes?.find((row) => row.id === stored.id);
      if (!created) {
        throw { code: "unknown_tax", detail: "" };
      }
      return created;
    },
    async updateTax(id, input: RecurringTaxInput) {
      const index = book.taxes.findIndex((item) => item.id === id);
      if (index < 0) {
        throw { code: "unknown_tax", detail: "" };
      }
      book.taxes[index] = storeTax(book, id, input);
      const view = previewCashflow(book);
      const updated = view.taxes?.find((row) => row.id === id);
      if (!updated) {
        throw { code: "unknown_tax", detail: "" };
      }
      return updated;
    },
    async deleteTax(id) {
      const next = book.taxes.filter((item) => item.id !== id);
      if (next.length === book.taxes.length) {
        throw { code: "unknown_tax", detail: "" };
      }
      book.taxes = next;
    },
    async previewCsv(accountKey) {
      return {
        brokerProfile: "Kinworth CSV",
        accountName: accountKey,
        accountId: 1,
        accountWouldBeCreated: false,
        totalRows: 1,
        newRows: 1,
        duplicateRows: 0,
        skippedRows: 0,
        dateFrom: "2024-06-01",
        dateTo: "2024-06-01",
        securities: [
          {
            isin: "IE00SYNTH001",
            symbol: null,
            name: "Sample Commodity ETF",
            newRows: 1,
          },
        ],
        warnings: [],
        sampleNewRows: [
          {
            date: "2024-06-01",
            type: "Buy",
            isin: "IE00SYNTH001",
            symbol: null,
            securityName: "Sample Commodity ETF",
            amount: "30",
            currency: "CHF",
          },
        ],
        skipped: [],
        unknownCurrencies: [],
      };
    },
    async importCsv(accountKey) {
      const isin = `IE00SYNTH00${book.holdings.length + 1}`;
      book.holdings.push(
        holding({
          accountKey,
          isin,
          securityName: "Sample Commodity ETF",
          shares: "3",
          costBasisChf: "30",
          costBasis: convertFromChf("30", book.baseCurrency),
        }),
      );
      const flows = book.flows[accountKey] ?? emptyFlows();
      flows.transactionCount += 1;
      flows.buysChf = addDecimal(flows.buysChf, "30");
      book.flows[accountKey] = flows;
      book.hasTransactions = true;
      return {
        accountKey,
        sourceName: "sample.csv",
        parsed: 1,
        inserted: 1,
        duplicatesSkipped: 0,
      };
    },
    async loadAnalysis(range, ownerId) {
      return previewAnalysis(book, range, ownerId);
    },
    async saveSecurityProfile(isin, input) {
      book.profiles[isin] = { ...input };
    },
    async saveAllocationTargets(targets) {
      book.targets = structuredClone(targets);
      return targets;
    },
    async loadPlanning() {
      const people = book.members
        .filter((member) => member.kind === "person")
        .map((member) => book.pensions.find((plan) => plan.memberId === member.id) ?? emptyPension(member.id));
      return structuredClone({ goals: book.goals, people });
    },
    async createSavingGoal(input) {
      const goal = { ...storedGoal(input), id: book.nextGoalId++ };
      book.goals.push(goal);
      return { ...goal };
    },
    async updateSavingGoal(id, input) {
      if (!book.goals.some((goal) => goal.id === id)) {
        throw { code: "unknown_goal", detail: "" };
      }
      book.goals = book.goals.map((goal) => (goal.id === id ? { ...storedGoal(input), id } : goal));
      return { ...storedGoal(input), id };
    },
    async deleteSavingGoal(id) {
      if (!book.goals.some((goal) => goal.id === id)) {
        throw { code: "unknown_goal", detail: "" };
      }
      book.goals = book.goals.filter((goal) => goal.id !== id);
    },
    async savePensionPlan(memberId, input) {
      const plan = { ...input, memberId };
      book.pensions = [...book.pensions.filter((item) => item.memberId !== memberId), plan];
      return structuredClone(plan);
    },
    async loadProjectionHorizon() {
      return { horizonYears: previewHorizonYears, persisted: previewHorizonPersisted };
    },
    async saveProjectionHorizon(horizonYears) {
      previewHorizonYears = horizonYears;
      previewHorizonPersisted = true;
      return { horizonYears: previewHorizonYears, persisted: true };
    },
  };
}

/** The server stores plain decimals, whatever was typed. */
function storedGoal(input: SavingGoalInput): SavingGoalInput {
  return {
    ...input,
    targetChf: normalizeAmount(input.targetChf),
    monthlyChf: normalizeAmount(input.monthlyChf),
    savedChf: normalizeAmount(input.savedChf),
  };
}

/** Made-up returns that go up and down a little. Classes and targets are the stored ones. */
function previewAnalysis(book: Book, range: AnalysisRange, ownerId: number | null): InvestmentAnalysis {
  const today = new Date();
  const days = { YTD: 200, "1Y": 365, "3Y": 1096, MAX: 1500 }[range];
  const steps = 60;
  const pct = (perYear: number, step: number, swing: number) =>
    (((perYear * days) / 365) * (step / steps) + swing * Math.sin(step / 4) * (1 - step / steps)).toFixed(2);
  const points = Array.from({ length: steps + 1 }, (_, step) => {
    const date = new Date(today.getTime() - Math.round(days * (1 - step / steps)) * 86_400_000);
    return { date: date.toISOString().slice(0, 10), depotPct: pct(8.4, step, 1.6), indexPct: pct(9.1, step, 2.2) };
  });
  const growth = (perYear: number) => ({
    totalPct: pct(perYear, steps, 0),
    perYearPct: days > 366 ? String(perYear) : null,
  });
  return {
    range,
    ownerId,
    from: points[0].date,
    asOf: points[steps].date,
    depotReturn: growth(8.4),
    personalReturn: growth(7.6),
    indexReturn: growth(9.1),
    points,
    dividendsChf: "4",
    tradingFeesChf: "12",
    trades: 3,
    securities: [...new Set(book.holdings.map((row) => row.isin))].map((isin) => {
      const profile = book.profiles[isin];
      return {
        isin,
        assetClass: profile?.assetClass ?? (isin === "IE00SYNTH002" ? "bonds" : "stocks_world"),
        guessed: !profile?.assetClass,
        terPct: profile?.terPct ?? null,
      };
    }),
    targets: structuredClone(book.targets),
  };
}

function emptyPension(memberId: number): PensionPlan {
  return {
    memberId,
    birthYear: null,
    ahvMonthlyChf: null,
    fundMonthlyChf: null,
    buyInChf: null,
    pillar3aPayments: [],
  };
}

function holding(
  partial: Partial<HoldingRow> &
    Pick<HoldingRow, "accountKey" | "isin" | "securityName" | "shares" | "costBasisChf">,
): HoldingRow {
  return {
    costBasis: partial.costBasis ?? partial.costBasisChf,
    realizedPnlChf: "0",
    realizedPnl: "0",
    dividendsChf: "0",
    dividends: "0",
    figuresIncomplete: false,
    closed: false,
    price: null,
    priceCurrency: null,
    priceAsOf: null,
    priceSource: null,
    marketValue: null,
    unrealizedPnl: null,
    missingPrice: partial.price == null,
    missingFx: false,
    ownerId: partial.ownerId ?? null,
    ...partial,
  };
}

function mergePreviewHoldings(book: Book, fromIsin: string, toIsin: string) {
  const sources = book.holdings.filter((row) => row.isin === fromIsin);
  for (const source of sources) {
    const target = book.holdings.find(
      (row) => row.accountKey === source.accountKey && row.isin === toIsin,
    );
    if (target) {
      target.shares = addDecimal(target.shares, source.shares);
      target.costBasisChf = addDecimal(target.costBasisChf, source.costBasisChf);
      target.costBasis = addDecimal(target.costBasis ?? target.costBasisChf, source.costBasis ?? source.costBasisChf);
      target.securityName = target.securityName || source.securityName;
    } else {
      source.isin = toIsin;
    }
  }
  book.holdings = book.holdings.filter((row) => row.isin !== fromIsin);
}

function derive(book: Book, scope: string | null): Dashboard {
  const rows = book.holdings
    .filter((row) => scope === null || row.accountKey === scope)
    .map((row) => convertHolding(row, book.baseCurrency));
  const crypto = book.crypto.map((row) => convertCrypto(book, row));
  const manuals = book.manuals.map((row) => convertManual(row, book.baseCurrency));
  const accounts = book.accounts.map((account) =>
    account.kind === "crypto" ? walletSnapshot(account, crypto) : accountSnapshot(book, account),
  );
  const headline = headlineFor(book, rows, crypto, accounts, manuals);
  return {
    scope,
    headline,
    accounts,
    holdings: [...rows].sort(compareHoldings).map((row) => ({
      ...row,
      ownerId: book.accounts.find((account) => account.key === row.accountKey)?.ownerId ?? null,
    })),
    crypto,
    manuals: scope === null ? manuals : [],
    familyMembers: book.members,
    institutions: book.institutions.map(toInstitutionView),
    owners: ownerBreakdown(book, accounts, crypto, manuals, headline.portfolioValue),
    unpricedOpenCount:
      rows.filter((row) => !row.closed && row.marketValue === null).length +
      crypto.filter((row) => row.marketValue === null).length,
    unpricedPositionCount:
      rows.filter((row) => !row.closed && row.marketValue === null).length +
      crypto.filter((row) => row.marketValue === null).length,
    missingPriceCount:
      rows.filter((row) => !row.closed && row.missingPrice).length +
      crypto.filter((row) => row.missingPrice).length,
    missingFxCount:
      rows.filter((row) => row.missingFx).length +
      crypto.filter((row) => row.missingFx).length +
      manuals.filter((row) => row.missingFx).length,
    hasTransactions: book.hasTransactions,
    lastMarketRefreshAt: "2024-06-01T06:15:00Z",
    cachedQuoteCount: 0,
    fallbackQuoteCount: 0,
    missingHistoricalCount: 0,
  };
}

function accountSnapshot(book: Book, account: StoredAccount): AccountSnapshot {
  const rows = book.holdings
    .filter((row) => row.accountKey === account.key)
    .map((row) => convertHolding(row, book.baseCurrency));
  const rolled = rollup(rows);
  const flows = book.flows[account.key] ?? emptyFlows();
  const lines = book.cash[account.key] ?? [];
  const entries = [...(book.pillar2[account.key] ?? [])].sort((left, right) => right.year - left.year);
  const latest = entries[0];
  const cashLines = latest
    ? [{ currency: "CHF", amount: latest.valueChf, amountBase: latest.valueChf, updatedAt: latest.updatedAt, missingFx: false }]
    : toCashLines(lines, book.baseCurrency);
  return {
    key: account.key,
    kind: account.kind,
    name: account.name,
    cashBalanceChf: latest?.valueChf ?? chfAmount(lines),
    cashUpdatedAt: latest?.updatedAt ?? latestCashUpdate(lines),
    cashLines,
    cashTotalBase: latest?.valueChf ?? cashTotal(lines, book.baseCurrency),
    latestPillar2Year: latest?.year ?? null,
    pillar2Entries: entries,
    cashHistory: book.cashHistory[account.key] ?? [],
    ownerId: account.ownerId,
    institution: account.institution,
    institutionId: account.institutionId,
    category: account.category,
    investedCost: account.kind === "cash" ? "0" : rolled.invested,
    marketValue: account.kind === "cash" ? "0" : rolled.market,
    unrealizedPnl: account.kind === "cash" ? "0" : rolled.unrealized,
    realizedPnl: rolled.realized,
    dividends: convertFromChf(flows.dividendsChf, book.baseCurrency),
    interest: convertFromChf(flows.interestChf, book.baseCurrency),
    transactionCount: flows.transactionCount,
    pricesComplete: rolled.unpriced === 0,
    unpricedPositionCount: rolled.unpriced,
  };
}

/** A crypto wallet account, valued from the coins it holds. An empty wallet is worth zero. */
function walletSnapshot(account: StoredAccount, rows: CryptoRow[]): AccountSnapshot {
  const own = rows.filter((row) => row.accountKey === account.key);
  const valuedMarket = own.filter((row) => row.marketValue !== null);
  const market =
    valuedMarket.length === 0 && own.length > 0
      ? null
      : valuedMarket.reduce((sum, row) => addDecimal(sum, row.marketValue ?? "0"), "0");
  const cost = own.some((row) => row.costBasis === null)
    ? null
    : own.reduce((sum, row) => addDecimal(sum, row.costBasis ?? "0"), "0");
  const valuedUnrealized = own.filter((row) => row.unrealizedPnl !== null);
  const unrealized =
    valuedUnrealized.length === 0 && own.some((row) => row.marketValue === null)
      ? null
      : valuedUnrealized.reduce((sum, row) => addDecimal(sum, row.unrealizedPnl ?? "0"), "0");
  return {
    key: account.key,
    kind: "crypto",
    name: account.name,
    cashBalanceChf: "0",
    cashUpdatedAt: null,
    investedCost: cost,
    marketValue: market,
    unrealizedPnl: unrealized,
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 0,
    pricesComplete: own.every((row) => row.marketValue !== null),
    unpricedPositionCount: own.filter((row) => row.marketValue === null).length,
    cashLines: [],
    cashTotalBase: "0",
    ownerId: account.ownerId,
    institution: account.institution,
    institutionId: account.institutionId,
    category: "free_assets",
  };
}

function headlineFor(
  book: Book,
  rows: HoldingRow[],
  crypto: CryptoRow[],
  accounts: AccountSnapshot[],
  manuals: ManualRow[],
): Headline {
  const rolled = rollup(rows);
  const valuedCrypto = crypto.filter((row) => row.marketValue !== null);
  const cryptoMarket =
    valuedCrypto.length === 0 && crypto.length > 0
      ? null
      : valuedCrypto.reduce((sum, row) => addDecimal(sum, row.marketValue ?? "0"), "0");
  const cryptoCost = crypto
    .filter((row) => row.costBasis !== null)
    .reduce((sum, row) => addDecimal(sum, row.costBasis ?? "0"), "0");
  const cryptoUnrealized = crypto
    .filter((row) => row.unrealizedPnl !== null)
    .reduce((sum, row) => addDecimal(sum, row.unrealizedPnl ?? "0"), "0");
  const cashAccounts = accounts.filter((account) => account.kind !== "crypto");
  const cash = cashAccounts.reduce((sum, account) => addDecimal(sum, account.cashBalanceChf), "0");
  const cashLines = cashAccounts.flatMap((account) => account.cashLines);
  const cashTotals = cashAccounts.map((account) => account.cashTotalBase);
  const valuedCash = cashTotals.filter((value) => value !== null);
  const cashTotalBase =
    valuedCash.length === 0 && cashTotals.some((value) => value === null)
      ? null
      : valuedCash.reduce((sum, value) => addDecimal(sum, value ?? "0"), "0");
  const invested =
    rolled.invested === null ? cryptoCost : addDecimal(rolled.invested, cryptoCost);
  const valuedManualAssets = manuals.filter((row) => !row.isLiability && row.amountBase !== null);
  const missingManualAssets = manuals.some((row) => !row.isLiability && row.amountBase === null);
  const manualAssets =
    valuedManualAssets.length === 0 && missingManualAssets
      ? null
      : valuedManualAssets.reduce((sum, row) => addDecimal(sum, row.amountBase ?? "0"), "0");
  const valuedLiabilities = manuals.filter((row) => row.isLiability && row.amountBase !== null);
  const missingLiabilities = manuals.some((row) => row.isLiability && row.amountBase === null);
  const liabilities =
    valuedLiabilities.length === 0 && missingLiabilities
      ? null
      : valuedLiabilities.reduce((sum, row) => addDecimal(sum, row.amountBase ?? "0"), "0");
  const hasOpenHoldings = rows.some((row) => !row.closed);
  const market = combinePresent(rolled.market, hasOpenHoldings, cryptoMarket, crypto.length > 0);
  const assets = combinePresent(
    combinePresent(cashTotalBase, cashLines.length > 0, market, hasOpenHoldings || crypto.length > 0),
    cashLines.length > 0 || hasOpenHoldings || crypto.length > 0,
    manualAssets,
    manuals.some((row) => !row.isLiability),
  );
  // One unvalued liability empties net worth. The converted liabilities alone
  // would leave that debt out and report a total that is too high.
  const netWorth =
    missingLiabilities || liabilities === null
      ? null
      : assets === null
        ? negateDecimal(liabilities)
        : subtractDecimal(assets, liabilities);
  const cryptoUnrealizedTotal =
    crypto.length === 0
      ? "0"
      : crypto.some((row) => row.unrealizedPnl !== null)
        ? cryptoUnrealized
        : crypto.some((row) => row.costBasis !== null)
          ? null
          : "0";
  const unrealized = combinePresent(
    rolled.unrealized,
    hasOpenHoldings,
    cryptoUnrealizedTotal,
    crypto.length > 0,
  );
  const flows = Object.values(book.flows);
  const sumFlows = (pick: (flow: Flows) => string) =>
    flows.reduce((sum, flow) => addDecimal(sum, pick(flow)), "0");
  const missingFx =
    cashLines.some((line) => line.missingFx) ||
    convertFromChf("1", book.baseCurrency) === null ||
    rows.some((row) => row.missingFx) ||
    crypto.some((row) => row.missingFx);
  return {
    cashBalanceChf: cash,
    investedCost: invested,
    cashPlusCost: combinePresent(cashTotalBase, cashLines.length > 0, invested, hasOpenHoldings || crypto.length > 0),
    marketValue: market,
    unrealizedPnl: unrealized,
    portfolioValue: netWorth,
    realizedPnl: rolled.realized,
    dividends: convertFromChf(sumFlows((flow) => flow.dividendsChf), book.baseCurrency),
    interest: convertFromChf(sumFlows((flow) => flow.interestChf), book.baseCurrency),
    buys: convertFromChf(sumFlows((flow) => flow.buysChf), book.baseCurrency),
    sells: convertFromChf(sumFlows((flow) => flow.sellsChf), book.baseCurrency),
    transactionCount: flows.reduce((sum, flow) => sum + flow.transactionCount, 0),
    fxCount: flows.reduce((sum, flow) => sum + flow.fxCount, 0),
    pricesComplete: rolled.unpriced === 0 && crypto.every((row) => row.marketValue !== null),
    figuresIncomplete: rows.some((row) => row.figuresIncomplete),
    baseCurrency: book.baseCurrency,
    cashLines,
    cashTotalBase,
    pricesAsOf: book.pricesAsOf,
    fxAsOf: book.fxAsOf,
    missingFx: missingFx || manuals.some((row) => row.missingFx),
    manualAssetsTotal: manualAssets,
    liabilitiesTotal: liabilities,
  };
}

function convertHolding(row: HoldingRow, baseCurrency: string): HoldingRow {
  const costBasis = convertFromChf(row.costBasisChf, baseCurrency);
  const marketValue = row.marketValue === null ? null : convertFromChf(row.marketValue, baseCurrency);
  const unrealized =
    marketValue === null || costBasis === null
      ? null
      : row.shares.startsWith("-")
        ? addDecimal(costBasis, marketValue)
        : subtractDecimal(marketValue, costBasis);
  return {
    ...row,
    costBasis,
    marketValue: row.closed ? "0" : marketValue,
    unrealizedPnl: row.closed ? "0" : unrealized,
    realizedPnl: convertFromChf(row.realizedPnlChf, baseCurrency),
    dividends: convertFromChf(row.dividendsChf, baseCurrency),
    missingPrice: !row.closed && row.price === null,
    missingFx: costBasis === null || (row.price !== null && marketValue === null),
  };
}

function convertCrypto(book: Book, row: StoredCrypto): CryptoRow {
  const baseCurrency = book.baseCurrency;
  const wallet = book.accounts.find((account) => account.key === row.accountKey);
  const nativeMarket =
    row.price === null ? null : multiplyDecimal(row.quantity, row.price);
  const marketValue =
    nativeMarket === null || row.priceCurrency === null
      ? null
      : convertCash(nativeMarket, row.priceCurrency, baseCurrency);
  const nativeCost =
    row.avgBuyPrice === null ? null : multiplyDecimal(row.quantity, row.avgBuyPrice);
  const costBasis =
    nativeCost === null || row.costCurrency === null
      ? null
      : convertCash(nativeCost, row.costCurrency, baseCurrency);
  const unrealized =
    marketValue === null || costBasis === null ? null : subtractDecimal(marketValue, costBasis);
  return {
    id: row.id,
    symbol: row.symbol,
    name: row.name,
    walletLabel: wallet?.name ?? row.accountKey,
    accountKey: row.accountKey,
    quantity: row.quantity,
    avgBuyPrice: row.avgBuyPrice,
    costCurrency: row.costCurrency,
    costBasis,
    price: row.price,
    priceCurrency: row.priceCurrency,
    priceAsOf: row.priceAsOf,
    priceSource: row.priceSource,
    marketValue,
    unrealizedPnl: unrealized,
    missingPrice: row.price === null,
    missingFx: row.price !== null && marketValue === null,
    ownerId: wallet?.ownerId ?? null,
    institution: wallet?.institution ?? null,
  };
}

function previewDetail(book: Book, query: PositionQuery): PositionDetail {
  const dashboard = derive(book, null);
  if (query.kind === "security") {
    const row = dashboard.holdings.find(
      (item) => item.accountKey === query.accountKey && item.isin === query.instrument,
    );
    if (!row) {
      throw { code: "database", detail: "" };
    }
    // The ledger knows the cost of a security in CHF only.
    const costBasisNative = (row.priceCurrency ?? "CHF") === "CHF" ? row.costBasisChf : null;
    return {
      kind: "security",
      name: row.securityName,
      instrument: row.isin,
      accountKey: row.accountKey,
      accountName: row.accountKey,
      nativeCurrency: row.priceCurrency ?? "CHF",
      quantity: row.shares,
      avgCostNative: divideSafe(costBasisNative, row.shares),
      avgCostBase: divideSafe(row.costBasis, row.shares),
      costBasisNative,
      costBasisBase: row.costBasis,
      price: row.price,
      priceDate: row.priceAsOf,
      priceSource: row.priceSource,
      fxRate: row.priceCurrency && row.priceCurrency !== dashboard.headline.baseCurrency ? TO_CHF[row.priceCurrency] ?? null : "1",
      fxPair: row.priceCurrency ? `${row.priceCurrency}/${dashboard.headline.baseCurrency}` : null,
      marketValueNative: row.price === null ? null : multiplyDecimal(row.shares, row.price),
      marketValueBase: row.marketValue,
      unrealizedPnl: row.unrealizedPnl,
      unrealizedPnlPct: ratio(row.unrealizedPnl, row.costBasis),
      realizedPnl: row.realizedPnl,
      dividends: row.dividends,
      portfolioWeightPct: ratio(row.marketValue, previewAssetsTotal(dashboard)),
      missingPrice: row.missingPrice,
      missingFx: row.missingFx,
      editable: false,
      ticker: book.listings[row.isin]?.symbol ?? null,
      listingExchange: book.listings[row.isin]?.exchange ?? null,
      listingCurrency: book.listings[row.isin]?.currency ?? null,
      listingSource: book.listings[row.isin]?.source ?? null,
      transactions: [
        {
          tradeDate: "2024-01-15",
          kind: "Buy",
          quantity: row.shares,
          price: row.costBasisChf,
          fees: "0",
          amount: row.costBasisChf,
          currency: "CHF",
        },
      ],
    };
  }
  if (query.kind === "manual") {
    const row = dashboard.manuals.find((item) => String(item.id) === query.instrument);
    if (!row) {
      throw { code: "unknown_manual", detail: "" };
    }
    return {
      kind: "manual",
      name: row.name,
      instrument: String(row.id),
      accountKey: `manual:${row.id}`,
      accountName: row.category,
      nativeCurrency: row.currency,
      quantity: "1",
      avgCostNative: row.amount,
      avgCostBase: row.amountBase,
      costBasisNative: row.amount,
      costBasisBase: row.amountBase,
      price: row.amount,
      priceDate: row.updatedAt,
      priceSource: "manual",
      fxRate: row.currency === dashboard.headline.baseCurrency ? "1" : TO_CHF[row.currency] ?? null,
      fxPair: `${row.currency}/${dashboard.headline.baseCurrency}`,
      marketValueNative: row.isLiability ? negateDecimal(row.amount) : row.amount,
      marketValueBase: row.signedBase,
      unrealizedPnl: "0",
      unrealizedPnlPct: "0",
      realizedPnl: "0",
      dividends: "0",
      portfolioWeightPct: ratio(row.signedBase, previewAssetsTotal(dashboard)),
      missingPrice: false,
      missingFx: row.missingFx,
      editable: true,
      ticker: null,
      listingExchange: null,
      listingCurrency: null,
      listingSource: null,
      transactions: [],
    };
  }
  if (query.kind === "crypto") {
    const row = dashboard.crypto.find((item) => String(item.id) === query.instrument);
    if (!row) {
      throw { code: "unknown_crypto", detail: "" };
    }
    const nativeCurrency = row.priceCurrency ?? row.costCurrency ?? "USD";
    const nativeCost = row.costCurrency === nativeCurrency ? row.avgBuyPrice : null;
    return {
      kind: "crypto",
      name: row.name,
      instrument: row.symbol,
      accountKey: row.accountKey,
      accountName: row.walletLabel,
      nativeCurrency,
      quantity: row.quantity,
      avgCostNative: nativeCost,
      avgCostBase: divideSafe(row.costBasis, row.quantity),
      costBasisNative: nativeCost === null ? null : multiplyDecimal(row.quantity, nativeCost),
      costBasisBase: row.costBasis,
      price: row.price,
      priceDate: row.priceAsOf,
      priceSource: row.priceSource,
      fxRate: row.priceCurrency ? TO_CHF[row.priceCurrency] ?? null : null,
      fxPair: row.priceCurrency ? `${row.priceCurrency}/${dashboard.headline.baseCurrency}` : null,
      marketValueNative: row.price === null ? null : multiplyDecimal(row.quantity, row.price),
      marketValueBase: row.marketValue,
      unrealizedPnl: row.unrealizedPnl,
      unrealizedPnlPct: ratio(row.unrealizedPnl, row.costBasis),
      realizedPnl: "0",
      dividends: "0",
      portfolioWeightPct: ratio(row.marketValue, previewAssetsTotal(dashboard)),
      missingPrice: row.missingPrice,
      missingFx: row.missingFx,
      editable: true,
      ticker: row.symbol,
      listingExchange: null,
      listingCurrency: null,
      listingSource: null,
      transactions: [],
    };
  }
  const account = dashboard.accounts.find((item) => item.key === query.accountKey);
  const line = account?.cashLines.find((item) => item.currency === query.instrument);
  if (!account || !line) {
    throw { code: "unknown_account", detail: "" };
  }
  return {
    kind: "cash",
    name: line.currency,
    instrument: line.currency,
    accountKey: account.key,
    accountName: account.name,
    nativeCurrency: line.currency,
    quantity: line.amount,
    avgCostNative: line.amount,
    avgCostBase: line.amountBase,
    costBasisNative: line.amount,
    costBasisBase: line.amountBase,
    price: "1",
    priceDate: dashboard.headline.fxAsOf,
    priceSource: "preview",
    fxRate: line.currency === dashboard.headline.baseCurrency ? "1" : TO_CHF[line.currency] ?? null,
    fxPair: `${line.currency}/${dashboard.headline.baseCurrency}`,
    marketValueNative: line.amount,
    marketValueBase: line.amountBase,
    unrealizedPnl: "0",
    unrealizedPnlPct: "0",
    realizedPnl: "0",
    dividends: "0",
    portfolioWeightPct: ratio(line.amountBase, previewAssetsTotal(dashboard)),
    missingPrice: false,
    missingFx: line.missingFx,
    editable: true,
    ticker: null,
    listingExchange: null,
    listingCurrency: null,
    listingSource: null,
    transactions: [],
  };
}

function listing(isin: string, symbol: string, exchange: string, currency: string): ListingView {
  return {
    isin,
    exchange,
    symbol,
    currency,
    source: "manual",
    updatedAt: "2024-06-01T09:00:00Z",
  };
}

function previewAssetsTotal(dashboard: Dashboard): string | null {
  const net = dashboard.headline.portfolioValue;
  const liabilities = dashboard.headline.liabilitiesTotal;
  if (net === null) {
    return null;
  }
  return liabilities === null ? net : addDecimal(net, liabilities);
}

function snapshotFromDashboard(dashboard: Dashboard): NetWorthSnapshot {
  const headline = dashboard.headline;
  if (
    headline.portfolioValue === null ||
    headline.marketValue === null ||
    headline.cashTotalBase === null ||
    headline.unrealizedPnl === null
  ) {
    throw { code: "incomplete_valuation", detail: "" };
  }
  const cryptoTotal = dashboard.crypto.some((row) => row.marketValue === null)
    ? null
    : dashboard.crypto.reduce((sum, row) => addDecimal(sum, row.marketValue ?? "0"), "0");
  if (cryptoTotal === null) {
    throw { code: "incomplete_valuation", detail: "" };
  }
  const invested = dashboard.holdings
    .filter((row) => !row.closed)
    .reduce((sum, row) => addDecimal(sum, row.marketValue ?? "0"), "0");
  if (dashboard.holdings.some((row) => !row.closed && row.marketValue === null)) {
    throw { code: "incomplete_valuation", detail: "" };
  }
  const totals = wealthTotals(dashboard);
  return {
    snapshotDate: new Date().toISOString().slice(0, 10),
    baseCurrency: headline.baseCurrency,
    ownerId: null,
    totalNetWorth: totals.totalWealth ?? headline.portfolioValue,
    investedAssets: invested,
    cashTotal: headline.cashTotalBase,
    cryptoTotal,
    unrealizedPnl: headline.unrealizedPnl,
    recordedAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
    manualAssets: headline.manualAssetsTotal ?? "0",
    liabilities: headline.liabilitiesTotal ?? "0",
    freeAssets: totals.freeAssets ?? addDecimal(addDecimal(invested, headline.cashTotalBase), cryptoTotal),
    pillar3a: totals.pillar3a ?? "0",
    pillar2: totals.pillar2 ?? "0",
    isMonthlyCheckin: false,
    checkinNote: null,
    source: "auto",
  };
}

function upsertHistory(history: NetWorthSnapshot[], point: NetWorthSnapshot): NetWorthSnapshot[] {
  const next = history.filter(
    (row) => !(row.snapshotDate === point.snapshotDate && row.baseCurrency === point.baseCurrency),
  );
  next.push(point);
  next.sort((left, right) => (left.snapshotDate < right.snapshotDate ? -1 : 1));
  return next;
}

function isoToday(): string {
  return new Date().toISOString().slice(0, 10);
}

function timestampNow(): string {
  return new Date().toISOString().replace(/\.\d{3}Z$/, "Z");
}

/** Store the dated balances. The latest one of a currency is the current balance. */
function setCashHistory(book: Book, accountKey: string, rows: CashEntry[], currency: string): void {
  const sorted = [...rows].sort(
    (left, right) => left.currency.localeCompare(right.currency) || left.validFrom.localeCompare(right.validFrom),
  );
  book.cashHistory[accountKey] = sorted;
  const amount = sorted.filter((row) => row.currency === currency).at(-1)?.amount ?? "0";
  const lines = (book.cash[accountKey] ?? []).filter((line) => line.currency !== currency);
  if (amount !== "0") {
    lines.push({ currency, amount, updatedAt: timestampNow() });
    lines.sort((left, right) => (left.currency < right.currency ? -1 : 1));
  }
  book.cash[accountKey] = lines;
}

function syntheticHistory(dashboard: Dashboard): NetWorthSnapshot[] {
  const current = snapshotFromDashboard(dashboard);
  const points: NetWorthSnapshot[] = [];
  const end = new Date();
  const day = Math.min(end.getUTCDate(), 28);
  for (let offset = 11; offset >= 0; offset -= 1) {
    const date = new Date(Date.UTC(end.getUTCFullYear(), end.getUTCMonth() - offset, day));
    const snapshotDate = date.toISOString().slice(0, 10);
    const scale = offset === 0 ? 1 : 0.78 + (11 - offset) * 0.02;
    const investedAssets = scaleDecimal(current.investedAssets, scale);
    const cryptoTotal = scaleDecimal(current.cryptoTotal, scale);
    const cashTotal = current.cashTotal;
    const manualAssets = scaleDecimal(current.manualAssets, scale);
    const liabilities = current.liabilities;
    const freeAssets = scaleDecimal(current.freeAssets ?? "0", scale);
    const pillar3a = scaleDecimal(current.pillar3a ?? "0", scale);
    const pillar2 = scaleDecimal(current.pillar2 ?? "0", scale);
    const currentOther = subtractDecimal(
      current.totalNetWorth,
      addDecimal(addDecimal(current.freeAssets ?? "0", current.pillar3a ?? "0"), current.pillar2 ?? "0"),
    );
    const other = scaleDecimal(currentOther, scale);
    points.push({
      snapshotDate: offset === 0 ? current.snapshotDate : snapshotDate,
      baseCurrency: current.baseCurrency,
      ownerId: current.ownerId,
      totalNetWorth:
        offset === 0
          ? current.totalNetWorth
          : addDecimal(addDecimal(addDecimal(freeAssets, pillar3a), pillar2), other),
      investedAssets,
      cashTotal,
      cryptoTotal,
      unrealizedPnl: scaleDecimal(current.unrealizedPnl, scale),
      recordedAt: `${offset === 0 ? current.snapshotDate : snapshotDate}T09:00:00Z`,
      manualAssets,
      liabilities,
      freeAssets,
      pillar3a,
      pillar2,
      isMonthlyCheckin: offset % 3 === 0,
      checkinNote: offset % 3 === 0 ? "Monthly update" : null,
      source: offset % 3 === 0 ? "import" : "auto",
    });
  }
  return points;
}

function previewDepotHistory(query?: DepotHistoryQuery): DepotHistory {
  const range = query?.range ?? "1Y";
  const category = query?.category && query.category.length > 0 ? query.category : "all";
  const accountKey = query?.accountKey ?? null;
  const ownerId = query?.ownerId ?? null;
  const end = new Date();
  const asOf = end.toISOString().slice(0, 10);
  const months = range === "1M" ? 1 : range === "3M" ? 3 : range === "6M" ? 6 : range === "YTD" ? end.getUTCMonth() + 1 : range === "MAX" ? 18 : 12;
  const count = Math.max(3, Math.min(months, 8));
  const startFactor = range === "1M" ? 0.96 : range === "3M" ? 0.92 : range === "6M" ? 0.88 : range === "YTD" ? 0.84 : range === "MAX" ? 0.7 : 0.8;
  const visible = [
    { id: 1, key: FREE_ASSETS_ACCOUNT, name: "ETF", category: "free_assets", ownerId: 1, institution: "Broker Alpha", market: 1100, invested: 800 },
    { id: 2, key: PILLAR_3A_ACCOUNT, name: "ETF", category: "pillar3a", ownerId: 2, institution: "Broker Alpha", market: 400, invested: 300 },
  ].filter((account) => ownerId == null || account.ownerId === ownerId);
  const selected = visible.filter((account) => {
    if (accountKey) {
      return account.key === accountKey;
    }
    return category === "all" || account.category === category;
  });
  const currentMarket = selected.reduce((sum, account) => sum + account.market, 0);
  const invested = selected.reduce((sum, account) => sum + account.invested, 0);
  const points =
    selected.length === 0
      ? []
      : Array.from({ length: count }, (_, index) => {
          const date = new Date(Date.UTC(end.getUTCFullYear(), end.getUTCMonth() - (count - 1 - index), 1));
          const factor = startFactor + ((1 - startFactor) * index) / Math.max(count - 1, 1);
          const market = Math.round(currentMarket * factor);
          return {
            date: index === count - 1 ? asOf : date.toISOString().slice(0, 10),
            marketValueChf: String(market),
            investedCapitalChf: String(invested),
            unrealizedPnlChf: String(market - invested),
            returnPct: invested === 0 ? "0" : (((market - invested) / invested) * 100).toFixed(4),
          };
        });
  const latest = points[points.length - 1];
  return {
    range,
    category: accountKey ? "all" : category,
    accountId: null,
    accountKey,
    ownerId,
    asOf,
    points,
    summary: {
      marketValueChf: latest?.marketValueChf ?? "0",
      investedCapitalChf: latest?.investedCapitalChf ?? "0",
      unrealizedPnlChf: latest?.unrealizedPnlChf ?? "0",
      returnPct: latest?.returnPct ?? "0",
      realizedGainChf: "100",
      dividendsChf: "5",
    },
    coverage: {
      historicalFetched: true,
      marketSeriesCount: selected.length,
      fallbackCount: selected.length > 0 ? 1 : 0,
      fallbackPositions: selected.length > 0 ? [{ isin: "TEST00000001", name: "Synthetic Equity" }] : [],
    },
    accounts: visible.map((account) => ({
      id: account.id,
      key: account.key,
      name: account.name,
      category: account.category,
      ownerId: account.ownerId,
      institution: account.institution,
    })),
  };
}

function scaleDecimal(value: string, factor: number): string {
  return multiplyDecimal(value, factor.toFixed(4));
}

function rememberSnapshot(book: Book) {
  try {
    const point = snapshotFromDashboard(derive(book, null));
    book.history = upsertHistory(book.history, point);
  } catch {
    // Incomplete preview books keep the previous series.
  }
}

function storeCrypto(book: Book, id: number, input: CryptoInput): StoredCrypto {
  const symbol = input.symbol.trim().toUpperCase();
  const quantity = parseAmount(input.quantity);
  if (!symbol || quantity === null) {
    throw { code: "invalid_amount", detail: "" };
  }
  const wallet = book.accounts.find((account) => account.key === input.accountKey);
  if (!wallet) {
    throw { code: "unknown_account", detail: "" };
  }
  if (wallet.kind !== "crypto") {
    throw { code: "invalid_account", detail: "" };
  }
  if (book.crypto.some((row) => row.id !== id && row.accountKey === wallet.key && row.symbol === symbol)) {
    throw { code: "duplicate_crypto", detail: "" };
  }
  return {
    id,
    symbol,
    name: input.name?.trim() || CRYPTO_NAMES[symbol] || symbol,
    quantity,
    avgBuyPrice: input.avgBuyPrice ? parseAmount(input.avgBuyPrice) : null,
    costCurrency: input.costCurrency?.trim().toUpperCase() || (input.avgBuyPrice ? "CHF" : null),
    accountKey: wallet.key,
    price: null,
    priceCurrency: null,
    priceAsOf: null,
    priceSource: null,
  };
}

function toHoldingView(book: Book, row: StoredCrypto): CryptoHoldingView {
  const wallet = book.accounts.find((account) => account.key === row.accountKey);
  return {
    id: row.id,
    symbol: row.symbol,
    name: row.name,
    quantity: row.quantity,
    avgBuyPrice: row.avgBuyPrice,
    costCurrency: row.costCurrency,
    accountKey: row.accountKey,
    walletLabel: wallet?.name ?? row.accountKey,
    coingeckoId: null,
    ownerId: wallet?.ownerId ?? null,
    institution: wallet?.institution ?? null,
  };
}

/** Bank accounts and depots accept every pillar. A crypto wallet is always free assets. */
function previewPillar(kind: AccountKind, category: string | null | undefined): string {
  if (kind === "crypto") {
    return "free_assets";
  }
  return category === "pillar3a" || category === "pillar2" ? category : "free_assets";
}

function toLedgerAccount(account: StoredAccount): LedgerAccountView {
  return {
    key: account.key,
    kind: account.kind,
    name: account.name,
    category: account.category,
    ownerId: account.ownerId,
    institution: account.institution,
    institutionId: account.institutionId,
  };
}

function toInstitutionView(institution: StoredInstitution): InstitutionView {
  return {
    id: institution.id,
    name: institution.name,
    sortOrder: institution.sortOrder,
  };
}

function ensurePreviewInstitution(book: Book, raw: string | null | undefined): StoredInstitution | null {
  const name = raw?.trim() ?? "";
  if (!name) {
    return null;
  }
  const existing = book.institutions.find((item) => item.name === name);
  if (existing) {
    return existing;
  }
  const created = { id: book.nextInstitutionId, name, sortOrder: book.nextInstitutionId };
  book.nextInstitutionId += 1;
  book.institutions.push(created);
  return created;
}

function deletePreviewAccount(book: Book, accountKey: string, execute: boolean): DeleteImpact {
  const account = book.accounts.find((item) => item.key === accountKey);
  if (!account) {
    throw { code: "unknown_account", detail: "" };
  }
  const impact = impactForAccounts(book, "account", account.name, [account.key]);
  if (execute) {
    removePreviewAccounts(book, [account.key]);
  }
  return impact;
}

function deletePreviewInstitution(book: Book, id: number, execute: boolean): DeleteImpact {
  const institution = book.institutions.find((item) => item.id === id);
  if (!institution) {
    throw { code: "unknown_institution", detail: "" };
  }
  const keys = book.accounts
    .filter((account) => account.institutionId === id || account.institution === institution.name)
    .map((account) => account.key);
  const impact = impactForAccounts(book, "institution", institution.name, keys);
  if (execute) {
    removePreviewAccounts(book, keys);
    book.institutions = book.institutions.filter((item) => item.id !== id);
  }
  return impact;
}

function impactForAccounts(book: Book, kind: string, name: string, keys: string[]): DeleteImpact {
  const holdings = book.holdings.filter((row) => keys.includes(row.accountKey));
  const cashBalanceCount = keys.reduce((sum, key) => sum + (book.cash[key]?.length ?? 0), 0);
  const transactionCount = keys.reduce(
    (sum, key) => sum + (book.flows[key]?.transactionCount ?? 0),
    0,
  );
  return {
    kind,
    name,
    accountCount: keys.length,
    transactionCount,
    positionCount: holdings.length,
    cashBalanceCount,
    importBatchCount: transactionCount > 0 ? 1 : 0,
    cryptoHoldingCount: book.crypto.filter((row) => keys.includes(row.accountKey)).length,
    pillar2EntryCount: keys.reduce((sum, key) => sum + (book.pillar2[key]?.length ?? 0), 0),
  };
}

function mergePreviewPillar2History(
  book: Book,
  snapshots: NetWorthSnapshot[],
  ownerId: number | null,
): NetWorthSnapshot[] {
  const currentYear = new Date().getFullYear();
  const today = new Date().toISOString().slice(0, 10);
  const years = new Set<number>();
  for (const account of book.accounts) {
    if (account.category !== "pillar2") {
      continue;
    }
    if (ownerId !== null && account.ownerId !== ownerId) {
      continue;
    }
    for (const entry of book.pillar2[account.key] ?? []) {
      years.add(entry.year);
    }
  }
  if (years.size === 0) {
    return snapshots;
  }
  const existing = new Set(snapshots.map((point) => point.snapshotDate));
  const merged = [...snapshots];
  for (const year of [...years].sort((left, right) => left - right)) {
    const date = year < currentYear ? `${year}-12-31` : year === currentYear ? today : null;
    if (date === null || existing.has(date)) {
      continue;
    }
    const pillar2 = previewPillar2ForYear(book, year, ownerId);
    merged.push({
      snapshotDate: date,
      baseCurrency: book.baseCurrency,
      ownerId,
      totalNetWorth: pillar2,
      investedAssets: "0",
      cashTotal: pillar2,
      cryptoTotal: "0",
      unrealizedPnl: "0",
      recordedAt: `${date}T00:00:00Z`,
      manualAssets: "0",
      liabilities: "0",
      freeAssets: "0",
      pillar3a: "0",
      pillar2,
      isMonthlyCheckin: false,
      checkinNote: null,
      source: "manual",
    });
    existing.add(date);
  }
  merged.sort((left, right) => (left.snapshotDate < right.snapshotDate ? -1 : 1));
  return merged;
}

function previewPillar2ForYear(book: Book, year: number, ownerId: number | null): string {
  let total = "0";
  for (const account of book.accounts) {
    if (account.category !== "pillar2") {
      continue;
    }
    if (ownerId !== null && account.ownerId !== ownerId) {
      continue;
    }
    const entries = (book.pillar2[account.key] ?? [])
      .filter((entry) => entry.year <= year)
      .sort((left, right) => right.year - left.year);
    if (entries[0]) {
      total = addDecimal(total, entries[0].valueChf);
    }
  }
  return total;
}

function removePreviewAccounts(book: Book, keys: string[]) {
  book.accounts = book.accounts.filter((account) => !keys.includes(account.key));
  book.holdings = book.holdings.filter((row) => !keys.includes(row.accountKey));
  book.crypto = book.crypto.filter((row) => !keys.includes(row.accountKey));
  for (const goal of book.goals) {
    if (goal.accountKey !== null && keys.includes(goal.accountKey)) {
      goal.accountKey = null;
    }
  }
  for (const key of keys) {
    delete book.pillar2[key];
  }
  for (const key of keys) {
    delete book.cash[key];
    delete book.flows[key];
  }
}

function jointId(book: Book): number {
  return book.members.find((member) => member.kind === "joint")?.id ?? 3;
}

function convertManual(row: StoredManual, baseCurrency: string): ManualRow {
  const amountBase = convertCash(row.amount, row.currency, baseCurrency);
  return {
    id: row.id,
    name: row.name,
    category: row.category,
    isLiability: row.isLiability,
    amount: row.amount,
    currency: row.currency,
    ownerId: row.ownerId,
    notes: row.notes,
    institution: row.institution,
    amountBase,
    signedBase: amountBase === null ? null : row.isLiability ? negateDecimal(amountBase) : amountBase,
    missingFx: amountBase === null,
    updatedAt: row.updatedAt,
  };
}

function storeManual(book: Book, id: number, input: ManualItemInput): StoredManual {
  const amount = parseAmount(input.amount);
  const currency = input.currency.trim().toUpperCase();
  if (!input.name.trim() || amount === null || !/^[A-Z]{3}$/.test(currency)) {
    throw { code: "invalid_manual", detail: "" };
  }
  const category = input.category.trim();
  const liability = category === "mortgage" || category === "debt";
  return {
    id,
    name: input.name.trim(),
    category,
    isLiability: liability,
    amount,
    currency,
    ownerId: input.ownerId ?? jointId(book),
    notes: input.notes?.trim() || null,
    institution: input.institution?.trim() || null,
    updatedAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
  };
}

function toManualView(row: StoredManual): ManualItemView {
  return {
    id: row.id,
    name: row.name,
    category: row.category,
    isLiability: row.isLiability,
    amount: row.amount,
    currency: row.currency,
    ownerId: row.ownerId,
    notes: row.notes,
    institution: row.institution,
    updatedAt: row.updatedAt,
  };
}

function ownerBreakdown(
  book: Book,
  accounts: AccountSnapshot[],
  crypto: CryptoRow[],
  manuals: ManualRow[],
  total: string | null,
): OwnerBreakdown[] {
  return book.members.map((member) => {
    let net: string | null = "0";
    let valued = false;
    let missingOwner = false;
    for (const account of accounts) {
      if (account.kind === "crypto" || account.ownerId !== member.id) {
        continue;
      }
      if (account.marketValue === null) {
        missingOwner = true;
      } else {
        valued = true;
        net = addDecimal(net ?? "0", account.marketValue);
      }
      if (account.cashTotalBase === null) {
        missingOwner = true;
      } else {
        valued = true;
        net = addDecimal(net ?? "0", account.cashTotalBase);
      }
    }
    for (const holding of crypto) {
      if (holding.ownerId !== member.id) {
        continue;
      }
      if (holding.marketValue === null) {
        missingOwner = true;
      } else {
        valued = true;
        net = addDecimal(net ?? "0", holding.marketValue);
      }
    }
    for (const item of manuals) {
      if (item.ownerId !== member.id) {
        continue;
      }
      if (item.signedBase === null) {
        missingOwner = true;
      } else {
        valued = true;
        net = addDecimal(net ?? "0", item.signedBase);
      }
    }
    if (!valued && missingOwner) {
      net = null;
    }
    return {
      ownerId: member.id,
      name: member.name,
      kind: member.kind,
      netWorth: net,
      sharePct: ratio(net, total),
    };
  });
}

function ensureCashAccount(book: Book, accountKey: string) {
  if (!book.accounts.some((account) => account.key === accountKey)) {
    throw { code: "unknown_account", detail: "" };
  }
}

function emptyFlows(): Flows {
  return {
    dividendsChf: "0",
    interestChf: "0",
    buysChf: "0",
    sellsChf: "0",
    transactionCount: 0,
    fxCount: 0,
  };
}

function convertFromChf(amountChf: string, baseCurrency: string): string | null {
  if (baseCurrency === "CHF") {
    return amountChf;
  }
  const toChf = TO_CHF[baseCurrency];
  if (!toChf) {
    return null;
  }
  return divideDecimal(amountChf, toChf);
}

function chfAmount(lines: StoredCash[]): string {
  return lines
    .filter((line) => line.currency === "CHF")
    .reduce((sum, line) => addDecimal(sum, line.amount), "0");
}

function latestCashUpdate(lines: StoredCash[]): string | null {
  return lines.map((line) => line.updatedAt).sort().at(-1) ?? null;
}

function toCashLines(lines: StoredCash[], baseCurrency: string): CashLine[] {
  return lines.map((line) => {
    const amountBase = convertCash(line.amount, line.currency, baseCurrency);
    return {
      currency: line.currency,
      amount: line.amount,
      amountBase,
      updatedAt: line.updatedAt,
      missingFx: amountBase === null,
    };
  });
}

function convertCash(amount: string, currency: string, baseCurrency: string): string | null {
  if (currency === baseCurrency) {
    return amount;
  }
  const from = TO_CHF[currency];
  if (!from) {
    return null;
  }
  const inChf = multiplyDecimal(amount, from);
  return convertFromChf(inChf, baseCurrency);
}

function cashTotal(lines: StoredCash[], baseCurrency: string): string | null {
  let total = "0";
  let valued = false;
  let missing = false;
  for (const line of lines) {
    const converted = convertCash(line.amount, line.currency, baseCurrency);
    if (converted === null) {
      missing = true;
      continue;
    }
    valued = true;
    total = addDecimal(total, converted);
  }
  if (!valued && missing) {
    return null;
  }
  return total;
}

function sumPreview(left: string | null, right: string | null): string | null {
  if (left === null && right === null) {
    return null;
  }
  return addDecimal(left ?? "0", right ?? "0");
}

function combinePresent(
  left: string | null,
  leftPresent: boolean,
  right: string | null,
  rightPresent: boolean,
): string | null {
  if (!leftPresent && !rightPresent) {
    return "0";
  }
  if (leftPresent && rightPresent) {
    return sumPreview(left, right);
  }
  return leftPresent ? left : right;
}

function rollup(rows: HoldingRow[]): {
  invested: string | null;
  realized: string | null;
  market: string | null;
  unrealized: string | null;
  unpriced: number;
} {
  let invested = "0";
  let realized = "0";
  let market = "0";
  let unrealized = "0";
  let unpriced = 0;
  let valuedMarket = false;
  let valuedUnrealized = false;
  let missing = false;
  for (const row of rows) {
    if (row.realizedPnl === null) {
      missing = true;
    } else {
      realized = addDecimal(realized, row.realizedPnl);
    }
    if (row.closed) {
      continue;
    }
    if (!row.shares.startsWith("-")) {
      if (row.costBasis === null) {
        missing = true;
      } else {
        invested = addDecimal(invested, row.costBasis);
      }
    }
    if (row.marketValue !== null) {
      market = addDecimal(market, row.marketValue);
      valuedMarket = true;
      if (row.unrealizedPnl !== null) {
        unrealized = addDecimal(unrealized, row.unrealizedPnl);
        valuedUnrealized = true;
      }
    } else {
      unpriced += 1;
    }
  }
  return {
    invested: missing ? null : invested,
    realized: missing ? null : realized,
    market: !valuedMarket && unpriced > 0 ? null : market,
    unrealized: !valuedUnrealized && unpriced > 0 ? null : unrealized,
    unpriced,
  };
}

function compareHoldings(left: HoldingRow, right: HoldingRow): number {
  if (left.closed !== right.closed) {
    return left.closed ? 1 : -1;
  }
  if (left.securityName !== right.securityName) {
    return left.securityName < right.securityName ? -1 : 1;
  }
  return left.accountKey < right.accountKey ? -1 : left.accountKey > right.accountKey ? 1 : 0;
}

function expense(
  id: number,
  name: string,
  category: string,
  amount: string,
  frequency: string,
  ownerId: number,
): StoredExpense {
  return {
    id,
    name,
    category,
    amount,
    currency: "CHF",
    frequency,
    ownerId,
    notes: null,
    updatedAt: "2024-06-01T09:00:00Z",
  };
}

function storeExpense(book: Book, id: number, input: RecurringExpenseInput): StoredExpense {
  const name = input.name.trim();
  const amount = parseAmount(input.amount);
  const currency = input.currency.trim().toUpperCase();
  const category = input.category.trim().toLowerCase();
  const frequency = input.frequency.trim().toLowerCase();
  if (!name || amount === null || amount === "0" || amount.startsWith("-")) {
    throw { code: "invalid_expense", detail: "" };
  }
  if (!/^[A-Z]{3}$/.test(currency)) {
    throw { code: "invalid_currency", detail: "" };
  }
  if (!book.expenseCategories.some((item) => item.slug === category)) {
    throw { code: "invalid_expense", detail: "" };
  }
  if (!["monthly", "quarterly", "yearly"].includes(frequency)) {
    throw { code: "invalid_expense", detail: "" };
  }
  const ownerId = input.ownerId ?? jointId(book);
  if (!book.members.some((member) => member.id === ownerId)) {
    throw { code: "unknown_member", detail: "" };
  }
  return {
    id,
    name,
    category,
    amount,
    currency,
    frequency,
    ownerId,
    notes: input.notes?.trim() ? input.notes.trim() : null,
    updatedAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
  };
}

function saving(
  id: number,
  name: string,
  category: string,
  amount: string,
  frequency: string,
  ownerId: number,
): StoredSaving {
  return {
    id,
    name,
    category,
    amount,
    currency: "CHF",
    frequency,
    ownerId,
    notes: null,
    updatedAt: "2024-06-01T09:00:00Z",
    splits: [],
  };
}

function previewCashflow(book: Book) {
  return computePreviewCashflow(
    book.members,
    book.incomes,
    book.expenses,
    book.baseCurrency,
    book.savings,
    book.expenseCategories,
    book.savingCategories,
    book.taxes,
    book.taxCategories,
  );
}

function storeTax(book: Book, id: number, input: RecurringTaxInput): StoredTax {
  try {
    return storeSaving({ ...book, savingCategories: book.taxCategories }, id, input);
  } catch (err) {
    if (typeof err === "object" && err !== null && "code" in err && err.code === "invalid_saving") {
      throw { code: "invalid_tax", detail: "" };
    }
    throw err;
  }
}

function storeSaving(book: Book, id: number, input: RecurringSavingInput): StoredSaving {
  const name = input.name.trim();
  const amount = parseAmount(input.amount);
  const currency = input.currency.trim().toUpperCase();
  const category = input.category.trim().toLowerCase();
  const frequency = input.frequency.trim().toLowerCase();
  if (!name || amount === null || amount === "0" || amount.startsWith("-")) {
    throw { code: "invalid_saving", detail: "" };
  }
  if (!book.savingCategories.some((item) => item.slug === category)) {
    throw { code: "invalid_saving", detail: "" };
  }
  if (!["monthly", "quarterly", "yearly"].includes(frequency)) {
    throw { code: "invalid_saving", detail: "" };
  }
  const splits = (input.splits ?? [])
    .map((split) => ({ memberId: split.memberId, amount: parseAmount(split.amount) ?? "" }))
    .filter((split) => split.amount !== "");
  const ownerId = input.ownerId ?? splits[0]?.memberId ?? book.members.find((member) => member.kind === "person")?.id;
  if (ownerId == null || !book.members.some((member) => member.id === ownerId)) {
    throw { code: "unknown_member", detail: "" };
  }
  return {
    id,
    name,
    category,
    amount,
    currency,
    frequency,
    ownerId,
    notes: input.notes?.trim() ? input.notes.trim() : null,
    updatedAt: new Date().toISOString().replace(/\.\d{3}Z$/, "Z"),
    splits,
  };
}

function parseAmount(raw: string): string | null {
  const trimmed = raw.trim().replace(/['’\s]/g, "");
  if (!trimmed) {
    return null;
  }
  const normalized = trimmed.includes(",") && !trimmed.includes(".") ? trimmed.replace(",", ".") : trimmed;
  if (!/^-?\d+(\.\d+)?$/.test(normalized)) {
    return null;
  }
  return fromCanonical(normalized);
}

function fromCanonical(value: string): string {
  return addDecimal(value, "0");
}

function divideSafe(total: string | null, quantity: string): string | null {
  if (total === null || quantity === "0") {
    return null;
  }
  return divideDecimal(total, quantity);
}

function ratio(part: string | null, whole: string | null): string | null {
  if (part === null || whole === null || whole === "0") {
    return null;
  }
  return multiplyDecimal(divideDecimal(part, whole), "100");
}
