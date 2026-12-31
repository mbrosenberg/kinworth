/**
 * Monthly income after work in Switzerland, in today's purchasing power.
 *
 * AHV figures: leaflet 3.04 of the AHV/IV information centre, as of 2026.
 */

/** Ages the page compares. */
export const PENSION_AGES = [63, 65, 67] as const;
export type PensionAge = (typeof PENSION_AGES)[number];

/** Wealth is used up evenly until this age. */
export const PLANNING_AGE = 90;
const REFERENCE_AGE = 65;

/** AHV pension drawn early or late, compared with the pension at the reference age. */
const AHV_FACTOR: Record<PensionAge, number> = { 63: 0.864, 65: 1, 67: 1.108 };
/** The AHV pays a thirteenth pension each December. */
const AHV_PAYMENTS_PER_YEAR = 13;
/** Highest full AHV pension per month, by calendar year. */
const AHV_MAXIMUM: ReadonlyArray<readonly [year: number, amount: number]> = [
  [2025, 2520],
  [2027, 2560],
];
/** Married couples get at most this share of the highest single pension. */
const COUPLE_SHARE = 1.5;

export interface PensionPerson {
  birthYear: number;
  /** Monthly AHV pension at 65, or `null` when it is not entered. */
  ahvMonthly: number | null;
  /** Monthly pension of the pension fund at 65, or `null` when it is not entered. */
  fundMonthly: number | null;
}

export interface PensionWealth {
  /** Pillar 3a and free assets today, without the money of the saving goals. */
  start: number;
  /** Planned savings per month into both. */
  monthly: number;
  /** Savings that go into a goal first, and for how many months. */
  goals: Array<{ monthly: number; months: number }>;
}

export interface PensionAssumptions {
  /** Yearly return of pillar 3a and free assets. */
  returnRate: number;
  inflation: number;
  /** Change of the pension fund's pension per year of earlier or later retirement. */
  fundChangePerYear: number;
  /** Share of today's spending that is needed later. */
  needShare: number;
  /** Two married people share the AHV limit for couples. */
  married: boolean;
}

export const DEFAULT_PENSION_ASSUMPTIONS: PensionAssumptions = {
  returnRate: 0.03,
  inflation: 0.01,
  fundChangePerYear: 0.06,
  needShare: 1,
  married: true,
};

export interface PensionIncome {
  ahv: number;
  fund: number;
  wealth: number;
  total: number;
  /** What pillar 3a and free assets are worth when work ends. */
  capital: number;
  /** Years until everyone has reached the age. */
  years: number;
}

export function ahvMaximum(year: number): number {
  const known = AHV_MAXIMUM.filter(([from]) => from <= year).at(-1);
  return (known ?? AHV_MAXIMUM[0])[1];
}

/** Income once everyone has reached `age`. `null` without a birth year. */
export function pensionIncome(
  people: PensionPerson[],
  wealth: PensionWealth,
  assumptions: PensionAssumptions,
  age: PensionAge,
  year: number,
): PensionIncome | null {
  if (people.length === 0) {
    return null;
  }
  const years = Math.max(0, ...people.map((person) => person.birthYear + age - year));
  const ahv = (ahvAtReferenceAge(people, assumptions, year) * AHV_FACTOR[age] * AHV_PAYMENTS_PER_YEAR) / 12;
  const fundFactor = Math.max(0, 1 + (age - REFERENCE_AGE) * assumptions.fundChangePerYear);
  // The certificate names francs of that year, so they are worth less today.
  const fund =
    (sum(people.map((person) => person.fundMonthly)) * fundFactor) / (1 + assumptions.inflation) ** years;
  const growth = ((1 + assumptions.returnRate) / (1 + assumptions.inflation)) ** (1 / 12) - 1;
  const capital = capitalAfter(wealth, growth, years * 12);
  const fromWealth = monthlyDraw(capital, growth, (PLANNING_AGE - age) * 12);
  return { ahv, fund, wealth: fromWealth, total: ahv + fund + fromWealth, capital, years };
}

function ahvAtReferenceAge(people: PensionPerson[], assumptions: PensionAssumptions, year: number): number {
  const total = sum(people.map((person) => person.ahvMonthly));
  const couple = assumptions.married && people.length === 2;
  return couple ? Math.min(total, ahvMaximum(year) * COUPLE_SHARE) : total;
}

function capitalAfter(wealth: PensionWealth, growth: number, months: number): number {
  let capital = wealth.start;
  for (let month = 0; month < months; month += 1) {
    const forGoals = sum(wealth.goals.map((goal) => (month < goal.months ? goal.monthly : 0)));
    capital = capital * (1 + growth) + Math.max(0, wealth.monthly - forGoals);
  }
  return capital;
}

/** Even monthly payment that uses up a capital over a number of months. */
function monthlyDraw(capital: number, growth: number, months: number): number {
  return Math.abs(growth) < 1e-9 ? capital / months : (capital * growth) / (1 - (1 + growth) ** -months);
}

function sum(values: Array<number | null>): number {
  return values.reduce<number>((total, value) => total + (value ?? 0), 0);
}
