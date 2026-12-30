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
