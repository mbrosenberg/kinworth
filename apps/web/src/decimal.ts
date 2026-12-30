/** Exact decimal strings, shared by the browser preview. */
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

function fractionScale(value: string): number {
  const unsigned = value.startsWith("-") ? value.slice(1) : value;
  const fraction = unsigned.split(".")[1];
  return fraction ? fraction.length : 0;
}

function toScaled(value: string, scale: number): bigint {
  const negative = value.startsWith("-");
  const unsigned = negative ? value.slice(1) : value;
  const [whole, fraction = ""] = unsigned.split(".");
  const digits = `${whole}${fraction.padEnd(scale, "0")}`.replace(/^0+(?=\d)/, "") || "0";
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
