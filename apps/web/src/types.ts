/** Stored account key for free assets. Screen labels come from translations. */
export const FREE_ASSETS_ACCOUNT = "Freies";
/** Stored account key for pillar 3a. Screen labels come from translations. */
export const PILLAR_3A_ACCOUNT = "3a";
/** Stored label of the wallet a holding gets when none is entered. Its screen label comes from translations. */
export const DEFAULT_CRYPTO_WALLET = "Crypto";

export type BrokerAccountKey = string;
/** What an account holds: a depot, a bank account, or a crypto wallet. */
export type AccountKind = "broker" | "cash" | "crypto";
/** Pension pillar of an account. It does not depend on the account kind. */
export type AccountPillar = "free_assets" | "pillar3a" | "pillar2";
export type PositionKind = "security" | "cash" | "crypto" | "manual";
export type ManualCategory = "pillar2" | "real_estate" | "other_asset" | "mortgage" | "debt";

export interface Headline {
  cashBalanceChf: string;
  investedCost: string | null;
  cashPlusCost: string | null;
  marketValue: string | null;
  unrealizedPnl: string | null;
  portfolioValue: string | null;
  realizedPnl: string | null;
  dividends: string | null;
  interest: string | null;
  buys: string | null;
  sells: string | null;
  transactionCount: number;
  fxCount: number;
  pricesComplete: boolean;
  figuresIncomplete: boolean;
  baseCurrency: string;
  cashLines: CashLine[];
  cashTotalBase: string | null;
  pricesAsOf: string | null;
  fxAsOf: string | null;
  missingFx: boolean;
  manualAssetsTotal: string | null;
  liabilitiesTotal: string | null;
}

export interface CashLine {
  currency: string;
  amount: string;
  amountBase: string | null;
  updatedAt: string;
  missingFx: boolean;
}

export interface AccountSnapshot {
  key: string;
  kind: AccountKind;
  name: string;
  cashBalanceChf: string;
  cashUpdatedAt: string | null;
  investedCost: string | null;
  marketValue: string | null;
  unrealizedPnl: string | null;
  realizedPnl: string | null;
  dividends: string | null;
  interest: string | null;
  transactionCount: number;
  pricesComplete: boolean;
  unpricedPositionCount?: number;
  cashLines: CashLine[];
  cashTotalBase: string | null;
  ownerId: number | null;
  institution?: string | null;
  institutionId?: number | null;
  /** Pillar of the account. A crypto wallet is always `free_assets`. */
  category?: string;
  latestPillar2Year?: number | null;
  pillar2Entries?: Pillar2AnnualEntry[];
  /** Dated balances, oldest first per currency. */
  cashHistory?: CashEntry[];
}

export interface Pillar2AnnualEntry {
  year: number;
  valueChf: string;
  updatedAt: string;
}

export interface HoldingRow {
  accountKey: string;
  isin: string;
  securityName: string;
  shares: string;
  costBasisChf: string;
  costBasis: string | null;
  realizedPnlChf: string;
  realizedPnl: string | null;
  dividendsChf: string;
  dividends: string | null;
  figuresIncomplete: boolean;
  closed: boolean;
  price: string | null;
  priceCurrency: string | null;
  priceAsOf: string | null;
  priceSource: string | null;
  marketValue: string | null;
  unrealizedPnl: string | null;
  missingPrice: boolean;
  missingFx: boolean;
  ownerId: number | null;
}

export interface CryptoRow {
  id: number;
  symbol: string;
  name: string;
  /** Display name of the crypto wallet account that holds this coin. */
  walletLabel: string;
  /** Stored key of that wallet account. */
  accountKey: string;
  quantity: string;
  avgBuyPrice: string | null;
  costCurrency: string | null;
  costBasis: string | null;
  price: string | null;
  priceCurrency: string | null;
  priceAsOf: string | null;
  priceSource: string | null;
  marketValue: string | null;
  unrealizedPnl: string | null;
  missingPrice: boolean;
  missingFx: boolean;
  ownerId: number | null;
  institution?: string | null;
}

export interface ManualRow {
  id: number;
  name: string;
  category: ManualCategory | string;
  isLiability: boolean;
  amount: string;
  currency: string;
  ownerId: number;
  notes: string | null;
  institution?: string | null;
  amountBase: string | null;
  signedBase: string | null;
  missingFx: boolean;
  updatedAt: string;
}

export interface FamilyMember {
  id: number;
  name: string;
  kind: string;
  sortOrder: number;
}

export interface OwnerBreakdown {
  ownerId: number;
  name: string;
  kind: string;
  netWorth: string | null;
  sharePct: string | null;
}

export interface Dashboard {
  scope: string | null;
  headline: Headline;
  accounts: AccountSnapshot[];
  holdings: HoldingRow[];
  crypto: CryptoRow[];
  manuals: ManualRow[];
  familyMembers: FamilyMember[];
  institutions?: InstitutionView[];
  owners: OwnerBreakdown[];
  unpricedOpenCount: number;
  unpricedPositionCount?: number;
  missingPriceCount?: number;
  missingFxCount?: number;
  hasTransactions: boolean;
  lastMarketRefreshAt?: string | null;
  cachedQuoteCount?: number;
  fallbackQuoteCount?: number;
  missingHistoricalCount?: number;
}

export interface CashLineView {
  accountKey: string;
  currency: string;
  amount: string;
  updatedAt: string;
}

export interface LedgerAccountView {
  key: string;
  kind: string;
  name: string;
  category: string;
  ownerId: number | null;
  institution: string | null;
  institutionId?: number | null;
}

export interface InstitutionView {
  id: number;
  name: string;
  sortOrder: number;
  createdAt?: string;
  updatedAt?: string;
}

export interface DeleteImpact {
  kind: string;
  name: string;
  accountCount: number;
  transactionCount: number;
  positionCount: number;
  cashBalanceCount: number;
  importBatchCount: number;
  cryptoHoldingCount: number;
  pillar2EntryCount?: number;
}

export type DeletePreview = Promise<DeleteImpact>;
export type CreateAccountResult = Promise<boolean> | void;
export type CreateCoinResult = Promise<boolean> | void;

export interface AccountInput {
  name: string;
  kind: string;
  category?: string | null;
  ownerId?: number | null;
  institution?: string | null;
}

export interface AccountUpdate {
  name?: string | null;
  displayName?: string | null;
  category?: string | null;
  ownerId?: number | null;
  institution?: string | null;
}

/** One coin to store in the crypto wallet account named by `accountKey`. */
export interface CryptoInput {
  symbol: string;
  name?: string | null;
  quantity: string;
  avgBuyPrice?: string | null;
  costCurrency?: string | null;
  accountKey: string;
  coingeckoId?: string | null;
}

export interface CryptoHoldingView {
  id: number;
  symbol: string;
  name: string;
  quantity: string;
  avgBuyPrice: string | null;
  costCurrency: string | null;
  accountKey: string;
  walletLabel: string;
  coingeckoId: string | null;
  ownerId: number | null;
  institution?: string | null;
}

export interface PositionQuery {
  kind: PositionKind;
  accountKey: string;
  instrument: string;
}

export interface PositionLedgerRow {
  tradeDate: string;
  kind: string;
  quantity: string | null;
  price: string;
  fees: string | null;
  amount: string;
  currency: string;
}

export interface PositionDetail {
  kind: string;
  name: string;
  instrument: string;
  accountKey: string;
  accountName: string;
  nativeCurrency: string;
  quantity: string;
  avgCostNative: string | null;
  avgCostBase: string | null;
  costBasisNative: string | null;
  costBasisBase: string | null;
  price: string | null;
  priceDate: string | null;
  priceSource: string | null;
  fxRate: string | null;
  fxPair: string | null;
  marketValueNative: string | null;
  marketValueBase: string | null;
  unrealizedPnl: string | null;
  unrealizedPnlPct: string | null;
  realizedPnl: string | null;
  dividends: string | null;
  portfolioWeightPct: string | null;
  missingPrice: boolean;
  missingFx: boolean;
  /** A fill had no CHF value, so cost and unrealized figures are left empty. */
  figuresIncomplete?: boolean;
  editable: boolean;
  ticker: string | null;
  listingExchange: string | null;
  listingCurrency: string | null;
  listingSource: string | null;
  transactions: PositionLedgerRow[];
}

/** A balance that holds from `validFrom` until the next entry of its currency. */
export interface CashEntry {
  currency: string;
  validFrom: string;
  amount: string;
}

/** The part of a net worth value the charts draw. A stored snapshot is one too. */
export interface WealthPoint {
  snapshotDate: string;
  totalNetWorth: string;
  freeAssets?: string | null;
  pillar3a?: string | null;
  pillar2?: string | null;
  isMonthlyCheckin?: boolean;
  /** False when an amount that exists later is not known on this day. */
  complete?: boolean;
}

/** An amount that is not known before `knownFrom`. */
export interface WealthGap {
  kind: "account" | "crypto" | "property";
  accountKey: string | null;
  name: string | null;
  knownFrom: string;
}

/** Net worth per day since the first known amount. */
export interface WealthHistory {
  points: WealthPoint[];
  gaps: WealthGap[];
}

export interface NetWorthSnapshot {
  snapshotDate: string;
  baseCurrency: string;
  ownerId: number | null;
  totalNetWorth: string;
  investedAssets: string;
  cashTotal: string;
  cryptoTotal: string;
  unrealizedPnl: string;
  recordedAt: string;
  manualAssets: string;
  liabilities: string;
  freeAssets?: string | null;
  pillar3a?: string | null;
  pillar2?: string | null;
  isMonthlyCheckin?: boolean;
  checkinNote?: string | null;
  source?: string;
}

export interface HistoryStatus {
  autoSnapshotEnabled: boolean;
  scheduleTime: string;
  scheduleTimezone: string;
  lastSnapshotDate: string | null;
  lastSnapshotAt: string | null;
  lastImportAt?: string | null;
}

export interface HistoryImportReport {
  imported: number;
  skipped: number;
}

export interface DepotHistoryPoint {
  date: string;
  marketValueChf: string;
  investedCapitalChf: string;
  unrealizedPnlChf: string;
  returnPct: string;
}

export interface DepotFallbackPosition {
  isin: string;
  name: string;
}

export interface DepotHistoryCoverage {
  historicalFetched: boolean;
  marketSeriesCount: number;
  fallbackCount: number;
  fallbackPositions: DepotFallbackPosition[];
}

export interface DepotAccountOption {
  id: number;
  key: string;
  name: string;
  category: string;
  ownerId: number | null;
  institution?: string | null;
}

export interface DepotHistorySummary {
  marketValueChf: string;
  investedCapitalChf: string;
  unrealizedPnlChf: string;
  returnPct: string;
  realizedGainChf?: string;
  dividendsChf?: string;
}

export interface DepotHistory {
  range: string;
  category: string;
  accountId: number | null;
  accountKey: string | null;
  ownerId: number | null;
  asOf: string;
  points: DepotHistoryPoint[];
  summary: DepotHistorySummary;
  coverage: DepotHistoryCoverage;
  accounts: DepotAccountOption[];
}

export interface DepotHistoryQuery {
  ownerId?: number | null;
  category?: string | null;
  accountId?: number | null;
  accountKey?: string | null;
  range?: string | null;
}

export interface ManualItemInput {
  name: string;
  category: string;
  isLiability?: boolean | null;
  amount: string;
  currency: string;
  ownerId?: number | null;
  notes?: string | null;
  institution?: string | null;
}

export interface ManualItemView {
  id: number;
  name: string;
  category: string;
  isLiability: boolean;
  amount: string;
  currency: string;
  ownerId: number;
  notes: string | null;
  institution?: string | null;
  updatedAt: string;
}

export interface InstrumentTickerInput {
  isin: string;
  symbol: string;
  exchange?: string | null;
  currency?: string | null;
}

export interface ListingView {
  isin: string;
  exchange: string;
  symbol: string;
  currency: string;
  source: string;
  updatedAt: string;
}

export interface IsinAliasView {
  fromIsin: string;
  toIsin: string;
  note: string | null;
  createdAt: string;
}

export interface IsinAliasInput {
  fromIsin: string;
  toIsin: string;
  note?: string | null;
}

export interface ManualPriceInput {
  isin?: string | null;
  symbol?: string | null;
  date: string;
  price: string;
  currency: string;
}

/** The instrument whose manual price override is removed: an ISIN or a crypto symbol. */
export interface ManualPriceTarget {
  isin?: string | null;
  symbol?: string | null;
}

/** One statement row the server left out because it does not model the row's type. */
export interface ImportSkippedRow {
  /** One-based line number in the uploaded file. */
  line: number;
  /** The row's type label as written in the file, such as `Transfer`. */
  rowType: string;
}

export interface ImportReport {
  accountKey: string;
  sourceName: string | null;
  parsed: number;
  inserted: number;
  duplicatesSkipped: number;
  skippedRows?: ImportSkippedRow[];
}

export interface ImportPreviewSecurity {
  isin: string | null;
  symbol: string | null;
  name: string;
  newRows: number;
}

export interface ImportPreviewSampleRow {
  date: string;
  type: string;
  isin: string | null;
  symbol: string | null;
  securityName: string;
  amount: string;
  currency: string;
}

export interface ImportPreview {
  brokerProfile: string;
  accountName: string;
  accountId: number | null;
  accountWouldBeCreated: boolean;
  totalRows: number;
  newRows: number;
  duplicateRows: number;
  skippedRows: number;
  dateFrom: string | null;
  dateTo: string | null;
  securities: ImportPreviewSecurity[];
  warnings: string[];
  sampleNewRows: ImportPreviewSampleRow[];
  skipped?: ImportSkippedRow[];
  unknownCurrencies?: string[];
}

export interface RefreshFailure {
  instrument: string;
  reason: string;
}

export interface RefreshReport {
  listingsResolved: number;
  pricesUpdated: number;
  pricesSkipped: number;
  pricesFailed: number;
  cryptoUpdated: number;
  cryptoSkipped: number;
  cryptoFailed: number;
  fxUpdated: number;
  fxFailed: number;
  pricesAsOf: string | null;
  fxAsOf: string | null;
  failedPrices: RefreshFailure[];
  failedCrypto: RefreshFailure[];
  fxOk: boolean;
  fxError: string | null;
}

export interface CommandFailure {
  code: string;
  detail: string;
}

export interface MemberIncomeInput {
  monthlyGross: string;
  monthlyNet: string;
  monthlyAllowance?: string | null;
  salaryMonths: number;
  annualBonusGross?: string | null;
  annualBonusNet?: string | null;
  currency?: string | null;
}

export interface MemberIncomeView {
  memberId: number;
  monthlyGross: string;
  monthlyNet: string;
  monthlyAllowance: string;
  salaryMonths: number;
  annualBonusGross: string;
  annualBonusNet: string;
  currency: string;
  updatedAt: string;
}

export type CashflowCategoryKind = "expense" | "saving" | "tax";

export interface CashflowCategory {
  slug: string;
  kind: CashflowCategoryKind | string;
  name: string;
  color: string;
  isDefault: boolean;
  sortOrder: number;
  createdAt: string;
}

export interface CashflowCategoryInput {
  kind: CashflowCategoryKind;
  name: string;
  color: string;
}

export interface CashflowCategoryUpdate {
  name: string;
  color: string;
}

export interface SavingSplitInput {
  memberId: number;
  amount: string;
}

export interface RecurringSavingInput {
  name: string;
  category: string;
  amount: string;
  currency: string;
  frequency: string;
  ownerId?: number | null;
  notes?: string | null;
  splits?: SavingSplitInput[];
}

export interface SavingSplitView {
  memberId: number;
  amount: string;
  monthlyNative: string;
  amountBase: string | null;
  monthlyBase: string | null;
}

export interface RecurringSavingView {
  id: number;
  name: string;
  category: string;
  amount: string;
  currency: string;
  frequency: string;
  ownerId: number | null;
  notes: string | null;
  monthlyNative: string;
  annualNative: string;
  amountBase: string | null;
  monthlyBase: string | null;
  annualBase: string | null;
  missingFx: boolean;
  splits: SavingSplitView[];
}

export type RecurringTaxView = RecurringSavingView;
export type RecurringTaxInput = RecurringSavingInput;

export interface RecurringExpenseInput {
  name: string;
  category: string;
  amount: string;
  currency: string;
  frequency: string;
  ownerId?: number | null;
  notes?: string | null;
}

export interface RecurringExpenseView {
  id: number;
  name: string;
  category: string;
  amount: string;
  currency: string;
  frequency: string;
  ownerId: number | null;
  notes: string | null;
  monthlyNative: string;
  annualNative: string;
  amountBase: string | null;
  monthlyBase: string | null;
  annualBase: string | null;
  missingFx: boolean;
}

/** Stored income of one person and what follows from it alone. */
export interface PersonIncome {
  memberId: number;
  name: string;
  kind: string;
  currency: string;
  monthlyGross: string;
  monthlyNet: string;
  monthlyAllowance: string;
  salaryMonths: number;
  annualBonusGross: string;
  annualBonusNet: string;
  monthlyGrossBase: string | null;
  monthlyNetBase: string | null;
  monthlyAllowanceBase: string | null;
  annualBonusGrossBase: string | null;
  annualBonusNetBase: string | null;
  annualGrossBase: string | null;
  annualNetBase: string | null;
  avgMonthlyNetBase: string | null;
  deductionRatePct: string | null;
  salaryNetMonthly: string | null;
  allowanceMonthly: string | null;
  totalIncomeMonthly: string | null;
  regularMonthlyIncome: string | null;
  thirteenthSalaryBase: string | null;
  thirteenthSalaryGrossBase: string | null;
  yearEndExtraBase: string | null;
  missingFx: boolean;
  hasIncome: boolean;
}

/** Income of one person next to expenses, taxes, and savings. */
export interface PersonCashflow extends PersonIncome {
  incomeSharePct: string | null;
  expensesMonthly: string | null;
  expenseRatePct: string | null;
  expenseAfterTaxPct: string | null;
  taxesMonthly: string | null;
  taxesRatePct: string | null;
  savingsMonthly: string | null;
  savingsRatePct: string | null;
  savingsAfterTaxPct: string | null;
  freeMonthly: string | null;
  freeRatePct: string | null;
  incomeAfterTaxMonthly: string | null;
  incomeAnnual: string | null;
  expensesAnnual: string | null;
  taxesAnnual: string | null;
  savingsAnnual: string | null;
  freeAnnual: string | null;
  incomeAfterTaxAnnual: string | null;
  incomeShareAnnualPct: string | null;
  expenseRateAnnualPct: string | null;
  expenseAfterTaxAnnualPct: string | null;
  taxesRateAnnualPct: string | null;
  savingsRateAnnualPct: string | null;
  savingsAfterTaxAnnualPct: string | null;
  freeRateAnnualPct: string | null;
}

export interface HouseholdTotals {
  monthlyNetIncome: string | null;
  monthlyExpenses: string | null;
  monthlySurplus: string | null;
  savingsRatePct: string | null;
  annualGrossIncome: string | null;
  annualNetIncome: string | null;
  annualExpenses: string | null;
  annualSavings: string | null;
}

export interface PeriodTotals {
  income: string | null;
  taxes: string | null;
  expenses: string | null;
  savings: string | null;
  free: string | null;
  incomeAfterTax: string | null;
  taxesSharePct: string | null;
  expenseSharePct: string | null;
  savingsSharePct: string | null;
  freeSharePct: string | null;
  expenseAfterTaxPct: string | null;
  savingsAfterTaxPct: string | null;
  thirteenthSalaryBase: string | null;
  annualBonusBase: string | null;
  yearEndExtraBase: string | null;
}

export interface PersonPeriodTotals {
  memberId: number;
  name: string;
  income: string | null;
  taxes: string | null;
  expenses: string | null;
  savings: string | null;
  free: string | null;
  incomeAfterTax: string | null;
  incomeSharePct: string | null;
  taxesRatePct: string | null;
  expenseRatePct: string | null;
  savingsRatePct: string | null;
  freeRatePct: string | null;
  expenseAfterTaxPct: string | null;
  savingsAfterTaxPct: string | null;
  thirteenthSalaryBase: string | null;
  annualBonusBase: string | null;
  yearEndExtraBase: string | null;
}

export interface CategoryBreakdown {
  category: string;
  monthlyBase: string | null;
  sharePct: string | null;
}

export interface CashflowView {
  baseCurrency: string;
  members: FamilyMember[];
  incomes: MemberIncomeView[];
  expenses: RecurringExpenseView[];
  savings: RecurringSavingView[];
  taxes: RecurringTaxView[];
  people: PersonCashflow[];
  householdBase: HouseholdTotals;
  householdIncl: HouseholdTotals;
  householdMonthly: PeriodTotals;
  householdAnnual: PeriodTotals;
  peopleMonthly: PersonPeriodTotals[];
  peopleAnnual: PersonPeriodTotals[];
  expenseCategories: CashflowCategory[];
  savingCategories: CashflowCategory[];
  taxCategories: CashflowCategory[];
  expenseCategoryBreakdown: CategoryBreakdown[];
  savingCategoryBreakdown: CategoryBreakdown[];
  taxCategoryBreakdown: CategoryBreakdown[];
  allowanceMonthly: string | null;
  missingFx: boolean;
}

/** Something the household saves for. */
export interface SavingGoal {
  id: number;
  name: string;
  targetChf: string;
  monthlyChf: string;
  /** Month in which the money is needed, as `2028-12`. */
  dueMonth: string | null;
  /** Account that holds the money. */
  accountKey: string | null;
  /** Amount already saved. It counts only without an account. */
  savedChf: string;
  ownerId: number;
}

export type SavingGoalInput = Omit<SavingGoal, "id">;

export interface Pillar3aPayment {
  year: number;
  amountChf: string;
}

/** Pension details of one person. A missing value is `null`. */
export interface PensionPlan {
  memberId: number;
  birthYear: number | null;
  ahvMonthlyChf: string | null;
  fundMonthlyChf: string | null;
  buyInChf: string | null;
  pillar3aPayments: Pillar3aPayment[];
}

export type PensionPlanInput = Omit<PensionPlan, "memberId">;

export interface PlanningView {
  goals: SavingGoal[];
  people: PensionPlan[];
}

/** What a security invests in. */
export type AssetClass =
  | "stocks_world"
  | "stocks_swiss"
  | "bonds"
  | "real_estate"
  | "commodities"
  | "mixed"
  | "crypto";

export type AnalysisRange = "YTD" | "1Y" | "3Y" | "MAX";

export interface PeriodReturn {
  totalPct: string;
  /** Only for a period longer than a year. */
  perYearPct: string | null;
}

export interface AnalysisPoint {
  date: string;
  depotPct: string;
  /** `null` on a day for which the index has no close. */
  indexPct: string | null;
}

export interface SecurityProfile {
  isin: string;
  assetClass: AssetClass;
  /** The class comes from the name and nobody confirmed it. */
  guessed: boolean;
  terPct: string | null;
}

export interface SecurityProfileInput {
  assetClass: AssetClass | null;
  terPct: string | null;
}

export interface AllocationTarget {
  assetClass: AssetClass;
  pct: string;
}

/** Returns, costs, and targets of the depots over one period. */
export interface InvestmentAnalysis {
  range: AnalysisRange;
  ownerId: number | null;
  /** First day of the period, or `null` without a transaction. */
  from: string | null;
  asOf: string;
  depotReturn: PeriodReturn | null;
  personalReturn: PeriodReturn | null;
  indexReturn: PeriodReturn | null;
  points: AnalysisPoint[];
  dividendsChf: string;
  tradingFeesChf: string;
  trades: number;
  securities: SecurityProfile[];
  targets: AllocationTarget[];
}
