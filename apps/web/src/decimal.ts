/** Decimal arithmetic on strings, so amounts never pass through a float. */

/** Add two decimal strings exactly. */
export function addDecimal(left: string, right: string): string {
  const scale = Math.max(fractionScale(left), fractionScale(right));
  return fromScaled(toScaled(left, scale) + toScaled(right, scale), scale);
}

/** Subtract two canonical decimal strings. */
export function subtractDecimal(left: string, right: string): string {
  return addDecimal(left, negateDecimal(right));
}

/** Negate a canonical decimal string. */
export function negateDecimal(value: string): string {
  if (value === "0" || value === "-0") {
    return "0";
  }
  return value.startsWith("-") ? value.slice(1) : `-${value}`;
}

/** Multiply two decimal strings. Digits after the eighth decimal of a factor are cut off. */
export function multiplyDecimal(left: string, right: string): string {
  return fromScaled(toScaled(left, 8) * toScaled(right, 8), 16);
}

/** Divide two decimal strings and cut the result off after eight decimals. The divisor must not be zero. */
export function divideDecimal(left: string, right: string): string {
  const scale = 8;
  const numerator = toScaled(left, scale) * 10n ** BigInt(scale);
  return fromScaled(numerator / toScaled(right, scale), scale);
}

/** `part` as a percentage of `whole`, cut off after `scale` decimals. Zero when `whole` is zero. */
export function percentOf(part: string, whole: string, scale: number): string {
  const numerator = toScaled(part, scale) * 100n * 10n ** BigInt(scale);
  const denominator = toScaled(whole, scale);
  if (denominator === 0n) {
    return "0";
  }
  return fromScaled(numerator / denominator, scale);
}

function fractionScale(value: string): number {
  const unsigned = value.startsWith("-") ? value.slice(1) : value;
  const fraction = unsigned.split(".")[1];
  return fraction ? fraction.length : 0;
}

/** The value as an integer of `scale` decimals. Further digits are cut off. */
function toScaled(value: string, scale: number): bigint {
  const negative = value.startsWith("-");
  const unsigned = negative ? value.slice(1) : value;
  const [whole, fraction = ""] = unsigned.split(".");
  const digits = `${whole}${fraction.padEnd(scale, "0").slice(0, scale)}`.replace(/^0+(?=\d)/, "") || "0";
  const scaled = BigInt(digits);
  return negative ? -scaled : scaled;
}

function fromScaled(value: bigint, scale: number): string {
  const negative = value < 0n;
  let digits = (negative ? -value : value).toString();
  if (scale > 0) {
    digits = digits.padStart(scale + 1, "0");
    const whole = digits.slice(0, -scale).replace(/^0+(?=\d)/, "") || "0";
    const fraction = digits.slice(-scale).replace(/0+$/, "");
    const body = fraction.length > 0 ? `${whole}.${fraction}` : whole;
    return negative && body !== "0" ? `-${body}` : body;
  }
  const body = digits.replace(/^0+(?=\d)/, "") || "0";
  return negative && body !== "0" ? `-${body}` : body;
}
