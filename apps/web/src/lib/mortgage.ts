/** Swiss mortgage affordability and equity engine (SBVg / bank practice). */

export type Pillar2Mode = "withdrawal" | "pledge";
/** `unknown` means that no income is recorded. */
export type AffordabilityVerdict = "affordable" | "tight" | "exceeded" | "unknown";
/** `hard_short` means that too little of the equity comes from outside the pension fund. */
export type EquityVerdict = "covered" | "tight" | "short" | "hard_short";
export type LimitingFactor = "affordability" | "equity" | "hard_equity";

export interface MortgageAssumptions {
  includePillar3a: boolean;
  includePillar2: boolean;
  pillar2Mode: Pillar2Mode;
  sideCostRate: number;
  liquidityReserve: number;
  withdrawalTaxRate: number;
  marketInterestRate: number;
  calculatoryInterestRate: number;
  maintenanceRate: number;
  amortizationYears: number;
  firstMortgageCeiling: number;
}

export interface MortgageInputs {
  freeWealth: number;
  pillar3a: number;
  pillar2: number;
  grossAnnualIncome: number;
}

export interface MortgageScenario {
  maxPurchasePrice: number;
  mortgageTotal: number;
  firstMortgage: number;
  secondMortgage: number;
  ltv: number;
  sideCosts: number;
  equityInProperty: number;
  annualAmortization: number;
  calculatoryMonthly: number;
  realisticMonthly: number;
  affordabilityRatio: number;
  pledgedPillar2Used: number;
  limitingFactor: LimitingFactor;
  hardEquity: number;
  totalEquity: number;
  hardEquityInProperty: number;
  withdrawnPillar2: number;
  /** Equity in the property plus the pledged pension fund, as a share of the price. */
  securedShare: number;
  affordability: AffordabilityVerdict;
  equity: EquityVerdict;
}

export interface MortgageResult {
  assumptions: MortgageAssumptions;
  inputs: MortgageInputs;
  hardEquity: number;
  totalEquity: number;
  taxPillar3a: number;
  taxPillar2: number;
  maxLtv: MortgageScenario;
  firstOnly: MortgageScenario;
}

export const DEFAULT_MORTGAGE_ASSUMPTIONS: MortgageAssumptions = {
  includePillar3a: true,
  includePillar2: true,
  pillar2Mode: "withdrawal",
  sideCostRate: 0.025,
  liquidityReserve: 0,
  withdrawalTaxRate: 0.05,
  marketInterestRate: 0.016,
  calculatoryInterestRate: 0.05,
  maintenanceRate: 0.01,
  amortizationYears: 15,
  firstMortgageCeiling: 0.65,
};

const HARD_EQUITY_SHARE = 0.1;
const MAX_LTV_WITHDRAWAL = 0.8;
const AFFORDABLE_RATIO = 1 / 3;
const TIGHT_RATIO = 0.36;
const TIGHT_EQUITY_SHARE = 0.18;
const EPS = 1e-9;

export function finiteNonNegative(value: number): number {
  return Number.isFinite(value) ? Math.max(0, value) : 0;
}

export function mergeAssumptions(
  partial: Partial<MortgageAssumptions> | null | undefined,
): MortgageAssumptions {
  const source = partial ?? {};
  return {
    includePillar3a: source.includePillar3a ?? DEFAULT_MORTGAGE_ASSUMPTIONS.includePillar3a,
    includePillar2: source.includePillar2 ?? DEFAULT_MORTGAGE_ASSUMPTIONS.includePillar2,
    pillar2Mode: source.pillar2Mode === "pledge" ? "pledge" : "withdrawal",
    sideCostRate: clampRate(source.sideCostRate, DEFAULT_MORTGAGE_ASSUMPTIONS.sideCostRate),
    liquidityReserve: finiteNonNegative(
      source.liquidityReserve ?? DEFAULT_MORTGAGE_ASSUMPTIONS.liquidityReserve,
    ),
    withdrawalTaxRate: clampRate(
      source.withdrawalTaxRate,
      DEFAULT_MORTGAGE_ASSUMPTIONS.withdrawalTaxRate,
    ),
    marketInterestRate: clampRate(
      source.marketInterestRate,
      DEFAULT_MORTGAGE_ASSUMPTIONS.marketInterestRate,
    ),
    calculatoryInterestRate: clampRate(
      source.calculatoryInterestRate,
      DEFAULT_MORTGAGE_ASSUMPTIONS.calculatoryInterestRate,
    ),
    maintenanceRate: clampRate(source.maintenanceRate, DEFAULT_MORTGAGE_ASSUMPTIONS.maintenanceRate),
    amortizationYears: Math.max(
      1,
      finiteNonNegative(source.amortizationYears ?? DEFAULT_MORTGAGE_ASSUMPTIONS.amortizationYears) ||
        DEFAULT_MORTGAGE_ASSUMPTIONS.amortizationYears,
    ),
    firstMortgageCeiling: clampCeiling(
      source.firstMortgageCeiling,
      DEFAULT_MORTGAGE_ASSUMPTIONS.firstMortgageCeiling,
    ),
  };
}

/** Evaluate one desired purchase price with the same engine as the maximum. */
export function evaluatePurchasePrice(
  inputs: MortgageInputs,
  assumptions: Partial<MortgageAssumptions> = {},
  purchasePrice: number,
): MortgageScenario {
  const result = calculateMortgage(inputs, assumptions);
  const resolved = result.assumptions;
  const pledgedPillar2 =
    resolved.includePillar2 && resolved.pillar2Mode === "pledge" ? finiteNonNegative(inputs.pillar2) : 0;
  const withdrawnPillar2 =
    resolved.includePillar2 && resolved.pillar2Mode === "withdrawal" ? finiteNonNegative(inputs.pillar2) : 0;
  const k = resolved.sideCostRate;
  const pHard = result.hardEquity / (HARD_EQUITY_SHARE + k);
  const pTotal =
    resolved.pillar2Mode === "pledge" && resolved.includePillar2
      ? (result.totalEquity + pledgedPillar2) / (1 - MAX_LTV_WITHDRAWAL + k)
      : result.totalEquity / (1 - MAX_LTV_WITHDRAWAL + k);
  const pIncome = incomeLimit(result.totalEquity, finiteNonNegative(inputs.grossAnnualIncome), resolved, true);
  return deriveScenario({
    maxPurchasePrice: finiteNonNegative(purchasePrice),
    hardEquity: result.hardEquity,
    totalEquity: result.totalEquity,
    withdrawnPillar2,
    pledgedPillar2,
    grossAnnualIncome: finiteNonNegative(inputs.grossAnnualIncome),
    assumptions: resolved,
    allowSecondMortgage: true,
    pHard,
    pTotal,
    pIncome,
  });
}

export function calculateMortgage(
  inputs: MortgageInputs,
  assumptions: Partial<MortgageAssumptions> = {},
): MortgageResult {
  const resolved = mergeAssumptions(assumptions);
  const freeWealth = finiteNonNegative(inputs.freeWealth);
  const pillar3a = finiteNonNegative(inputs.pillar3a);
  const pillar2 = finiteNonNegative(inputs.pillar2);
  const grossAnnualIncome = finiteNonNegative(inputs.grossAnnualIncome);
  const cleaned: MortgageInputs = { freeWealth, pillar3a, pillar2, grossAnnualIncome };

  const taxPillar3a = resolved.includePillar3a ? pillar3a * resolved.withdrawalTaxRate : 0;
  const taxPillar2 =
    resolved.includePillar2 && resolved.pillar2Mode === "withdrawal"
      ? pillar2 * resolved.withdrawalTaxRate
      : 0;
  const hardEquity = Math.max(
    0,
    freeWealth +
      (resolved.includePillar3a ? pillar3a : 0) -
      resolved.liquidityReserve -
      taxPillar3a -
      taxPillar2,
  );
  const withdrawnPillar2 =
    resolved.includePillar2 && resolved.pillar2Mode === "withdrawal" ? pillar2 : 0;
  const pledgedPillar2 =
    resolved.includePillar2 && resolved.pillar2Mode === "pledge" ? pillar2 : 0;
  const totalEquity = hardEquity + withdrawnPillar2;

  const maxLtv = scenarioMaxLtv({
    hardEquity,
    totalEquity,
    pledgedPillar2,
    withdrawnPillar2,
    grossAnnualIncome,
    assumptions: resolved,
  });
  const firstOnly = scenarioFirstOnly({
    hardEquity,
    totalEquity,
    pledgedPillar2,
    withdrawnPillar2,
    grossAnnualIncome,
    assumptions: resolved,
  });

  return {
    assumptions: resolved,
    inputs: cleaned,
    hardEquity,
    totalEquity,
    taxPillar3a,
    taxPillar2,
    maxLtv,
    firstOnly,
  };
}

/** Annual calculatory housing cost C(P) for a purchase price. */
export function calculatoryAnnualCost(
  purchasePrice: number,
  totalEquity: number,
  assumptions: MortgageAssumptions,
  options: { allowSecondMortgage: boolean },
): number {
  const price = finiteNonNegative(purchasePrice);
  if (price <= 0) {
    return 0;
  }
  const k = assumptions.sideCostRate;
  const mortgage = Math.max(0, (1 + k) * price - totalEquity);
  const firstCap = assumptions.firstMortgageCeiling * price;
  const second = options.allowSecondMortgage ? Math.max(0, mortgage - firstCap) : 0;
  const amortization = options.allowSecondMortgage ? second / assumptions.amortizationYears : 0;
  return (
    assumptions.calculatoryInterestRate * mortgage + amortization + assumptions.maintenanceRate * price
  );
}

function scenarioMaxLtv(args: ScenarioArgs): MortgageScenario {
  const { hardEquity, totalEquity, pledgedPillar2, withdrawnPillar2, grossAnnualIncome, assumptions } =
    args;
  const k = assumptions.sideCostRate;
  const pHard = hardEquity / (HARD_EQUITY_SHARE + k);
  const collateralEquity = totalEquity + pledgedPillar2;
  const pCollateral = collateralEquity / (1 - MAX_LTV_WITHDRAWAL + k);
  const pTotal =
    assumptions.pillar2Mode === "pledge" && assumptions.includePillar2
      ? Math.min(pCollateral, pHard)
      : totalEquity / (1 - MAX_LTV_WITHDRAWAL + k);
  const pEquity = Math.min(pHard, pTotal);
  const pIncome = incomeLimit(totalEquity, grossAnnualIncome, assumptions, true);
  const maxPurchasePrice = Math.max(0, Math.min(boundLimit(pEquity), boundLimit(pIncome)));
  return deriveScenario({
    maxPurchasePrice,
    hardEquity,
    totalEquity,
    withdrawnPillar2,
    pledgedPillar2,
    grossAnnualIncome,
    assumptions,
    allowSecondMortgage: true,
    pHard,
    pTotal: assumptions.pillar2Mode === "pledge" && assumptions.includePillar2 ? pCollateral : pTotal,
    pIncome,
  });
}

function scenarioFirstOnly(args: ScenarioArgs): MortgageScenario {
  const { hardEquity, totalEquity, pledgedPillar2, withdrawnPillar2, grossAnnualIncome, assumptions } =
    args;
  const k = assumptions.sideCostRate;
  const t1 = assumptions.firstMortgageCeiling;
  const pHard = hardEquity / (HARD_EQUITY_SHARE + k);
  const pFirstEquity = totalEquity / (1 - t1 + k);
  const pEquity = Math.min(pHard, pFirstEquity);
  const pIncome = incomeLimit(totalEquity, grossAnnualIncome, assumptions, false);
  const maxPurchasePrice = Math.max(0, Math.min(boundLimit(pEquity), boundLimit(pIncome)));
  return deriveScenario({
    maxPurchasePrice,
    hardEquity,
    totalEquity,
    withdrawnPillar2,
    pledgedPillar2,
    grossAnnualIncome,
    assumptions,
    allowSecondMortgage: false,
    pHard,
    pTotal: pFirstEquity,
    pIncome,
  });
}

interface ScenarioArgs {
  hardEquity: number;
  totalEquity: number;
  pledgedPillar2: number;
  withdrawnPillar2: number;
  grossAnnualIncome: number;
  assumptions: MortgageAssumptions;
}

function incomeLimit(
  totalEquity: number,
  grossAnnualIncome: number,
  assumptions: MortgageAssumptions,
  allowSecondMortgage: boolean,
): number {
  if (grossAnnualIncome <= 0) {
    return 0;
  }
  const budget = grossAnnualIncome / 3;
  const k = assumptions.sideCostRate;
  const r = assumptions.calculatoryInterestRate;
  const m = assumptions.maintenanceRate;
  const n = assumptions.amortizationYears;
  const t1 = assumptions.firstMortgageCeiling;
  const cashCeiling = totalEquity / (1 + k);
  const firstCeiling = totalEquity / (1 - t1 + k);

  const cashRoot = m > EPS ? budget / m : Number.POSITIVE_INFINITY;
  if (cashRoot <= cashCeiling + EPS) {
    return Math.max(0, cashRoot);
  }

  const firstDenom = r * (1 + k) + m;
  const firstRoot = firstDenom > EPS ? (budget + totalEquity * r) / firstDenom : Number.POSITIVE_INFINITY;
  if (!allowSecondMortgage) {
    if (firstRoot + EPS >= cashCeiling) {
      return Math.max(0, firstRoot);
    }
    return Math.max(0, cashRoot === Number.POSITIVE_INFINITY ? firstCeiling : cashRoot);
  }
  if (firstRoot > cashCeiling - EPS && firstRoot <= firstCeiling + EPS) {
    return Math.max(0, firstRoot);
  }

  const secondDenom = r * (1 + k) + (1 - t1 + k) / n + m;
  const secondRoot =
    secondDenom > EPS ? (budget + totalEquity * (r + 1 / n)) / secondDenom : Number.POSITIVE_INFINITY;
  return Math.max(0, secondRoot);
}

function deriveScenario(args: {
  maxPurchasePrice: number;
  hardEquity: number;
  totalEquity: number;
  withdrawnPillar2: number;
  pledgedPillar2: number;
  grossAnnualIncome: number;
  assumptions: MortgageAssumptions;
  allowSecondMortgage: boolean;
  pHard: number;
  pTotal: number;
  pIncome: number;
}): MortgageScenario {
  const price = Number.isFinite(args.maxPurchasePrice) ? Math.max(0, args.maxPurchasePrice) : 0;
  const k = args.assumptions.sideCostRate;
  const t1 = args.assumptions.firstMortgageCeiling;
  const mortgageTotal = price > 0 ? Math.max(0, (1 + k) * price - args.totalEquity) : 0;
  const firstMortgage = Math.min(mortgageTotal, t1 * price);
  const secondMortgage = args.allowSecondMortgage ? Math.max(0, mortgageTotal - firstMortgage) : 0;
  const cappedMortgage = args.allowSecondMortgage ? mortgageTotal : Math.min(mortgageTotal, firstMortgage);
  const ltv = price > 0 ? cappedMortgage / price : 0;
  const sideCosts = k * price;
  const equityInProperty = Math.max(0, price - cappedMortgage);
  const annualAmortization = args.allowSecondMortgage
    ? secondMortgage / args.assumptions.amortizationYears
    : 0;
  const calculatoryAnnual =
    args.assumptions.calculatoryInterestRate * cappedMortgage +
    annualAmortization +
    args.assumptions.maintenanceRate * price;
  const realisticAnnual =
    args.assumptions.marketInterestRate * cappedMortgage +
    annualAmortization +
    args.assumptions.maintenanceRate * price;
  const withdrawnUsed = Math.min(args.withdrawnPillar2, equityInProperty);
  const hardEquityInProperty = Math.max(0, equityInProperty - withdrawnUsed);
  const pledgedPillar2Used =
    Math.min(args.pledgedPillar2, Math.max(0, cappedMortgage - MAX_LTV_WITHDRAWAL * price));
  const affordabilityRatio = args.grossAnnualIncome > 0 ? calculatoryAnnual / args.grossAnnualIncome : 0;
  const securedShare = price > 0 ? (equityInProperty + pledgedPillar2Used) / price : 0;

  return {
    maxPurchasePrice: price,
    mortgageTotal: cappedMortgage,
    firstMortgage,
    secondMortgage,
    ltv,
    sideCosts,
    equityInProperty,
    annualAmortization,
    calculatoryMonthly: calculatoryAnnual / 12,
    realisticMonthly: realisticAnnual / 12,
    affordabilityRatio,
    pledgedPillar2Used,
    limitingFactor: limitingFactor(args.pHard, args.pTotal, args.pIncome, args.grossAnnualIncome),
    hardEquity: args.hardEquity,
    totalEquity: args.totalEquity,
    hardEquityInProperty,
    withdrawnPillar2: withdrawnUsed,
    securedShare,
    affordability: affordabilityVerdict(affordabilityRatio, args.grossAnnualIncome),
    equity: equityVerdict(price, args.pHard, args.pTotal, securedShare),
  };
}

function affordabilityVerdict(ratio: number, grossAnnualIncome: number): AffordabilityVerdict {
  if (grossAnnualIncome <= 0) {
    return "unknown";
  }
  if (ratio <= AFFORDABLE_RATIO + EPS) {
    return "affordable";
  }
  return ratio <= TIGHT_RATIO ? "tight" : "exceeded";
}

/** Compare a price with the highest prices that hard equity and total equity allow. */
function equityVerdict(price: number, pHard: number, pTotal: number, securedShare: number): EquityVerdict {
  // Prices are rounded to whole francs on screen.
  if (price > pHard + 0.5) {
    return "hard_short";
  }
  if (price <= pTotal + 0.5) {
    return "covered";
  }
  return securedShare >= TIGHT_EQUITY_SHARE ? "tight" : "short";
}

function limitingFactor(
  pHard: number,
  pTotal: number,
  pIncome: number,
  grossAnnualIncome: number,
): LimitingFactor {
  const equityCap = Math.min(boundLimit(pHard), boundLimit(pTotal));
  const incomeCap = boundLimit(pIncome);
  if (grossAnnualIncome <= 0 || incomeCap + 1e-6 < equityCap) {
    return "affordability";
  }
  if (boundLimit(pHard) + 1e-6 < boundLimit(pTotal)) {
    return "hard_equity";
  }
  return "equity";
}

function clampRate(value: number | undefined, fallback: number): number {
  if (value === undefined || !Number.isFinite(value)) {
    return fallback;
  }
  return Math.min(1, Math.max(0, value));
}

function clampCeiling(value: number | undefined, fallback: number): number {
  if (value === undefined || !Number.isFinite(value)) {
    return fallback;
  }
  return Math.min(0.8, Math.max(0.5, value));
}

/** Keep +Infinity so an unconstrained income limit does not collapse to zero. */
function boundLimit(value: number): number {
  if (value === Number.POSITIVE_INFINITY) {
    return value;
  }
  return Number.isFinite(value) ? Math.max(0, value) : 0;
}
