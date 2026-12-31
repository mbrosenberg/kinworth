/** Swiss pillar 3a contribution limits. */

/**
 * Highest yearly contribution in CHF for a person with a pension fund, by calendar year.
 * The Federal Social Insurance Office publishes a new amount when the AHV pension changes,
 * so check this table once a year.
 */
const ANNUAL_MAXIMUM_CHF: ReadonlyArray<readonly [year: number, amount: number]> = [
  [2023, 7056],
  [2025, 7258],
  [2027, 7373],
];

/** The limit for a year. A later year uses the last known amount. */
export function pillar3aMaximum(year: number): number {
  const known = ANNUAL_MAXIMUM_CHF.filter(([from]) => from <= year).at(-1);
  return (known ?? ANNUAL_MAXIMUM_CHF[0])[1];
}

/** First year whose missing contributions may be paid later. */
export const FIRST_GAP_YEAR = 2025;
/** A gap can be closed for this many years. */
const GAP_YEARS = 10;

export interface Pillar3aGap {
  year: number;
  amount: number;
  /** Last year in which the gap can be closed. */
  until: number;
}

export interface Pillar3aBackPayment {
  gaps: Pillar3aGap[];
  /** Highest back payment this year. It may not be more than one yearly contribution. */
  possible: number;
  /** The contribution of this year has to be paid in full first. */
  yearPaid: boolean;
}

/** Contributions one person can still pay later. A year without an entry is unknown and no gap. */
export function pillar3aBackPayment(
  payments: Array<{ year: number; amount: number }>,
  year: number,
): Pillar3aBackPayment {
  const paidIn = (of: number) => payments.find((payment) => payment.year === of)?.amount ?? null;
  const gaps: Pillar3aGap[] = [];
  for (let past = Math.max(FIRST_GAP_YEAR, year - GAP_YEARS); past < year; past += 1) {
    const paid = paidIn(past);
    const amount = paid === null ? 0 : pillar3aMaximum(past) - paid;
    if (amount > 0) {
      gaps.push({ year: past, amount, until: past + GAP_YEARS });
    }
  }
  return {
    gaps,
    possible: Math.min(
      pillar3aMaximum(year),
      gaps.reduce((total, gap) => total + gap.amount, 0),
    ),
    yearPaid: (paidIn(year) ?? 0) >= pillar3aMaximum(year),
  };
}
