import { daysBetween } from "../chart";
import { translate, type Locale, type MessageKey } from "./catalog";

/** Round a canonical decimal string to a fixed number of fraction digits. */
export function roundDecimal(value: string, digits: number): string {
  const negative = value.startsWith("-");
  const unsigned = negative ? value.slice(1) : value;
  const [wholeRaw, fraction = ""] = unsigned.split(".");
  const whole = wholeRaw.replace(/^0+(?=\d)/, "") || "0";
  if (fraction.length <= digits) {
    const padded = digits > 0 ? `${whole}.${fraction.padEnd(digits, "0")}` : whole;
    return negative && padded !== "0" && padded !== `0.${"0".repeat(digits)}` ? `-${padded}` : padded;
  }
  const head = `${whole}${fraction.slice(0, digits)}`;
  let scaled = BigInt(head.replace(/^0+(?=\d)/, "") || "0");
  if (Number(fraction[digits] ?? "0") >= 5) {
    scaled += 1n;
  }
  let body = scaled.toString();
  if (digits > 0) {
    body = body.padStart(digits + 1, "0");
    body = `${body.slice(0, -digits)}.${body.slice(-digits)}`;
  }
  body = body.replace(/^0+(?=\d)/, "");
  if (body.startsWith(".")) {
    body = `0${body}`;
  }
  return negative && scaled !== 0n ? `-${body}` : body;
}

/** Display money with exactly two fraction digits. */
export function formatMoney(locale: Locale, value: string): string {
  return formatAmount(locale, roundDecimal(value, 2), 2);
}

/** Display money as whole francs for overview rows. */
export function formatWholeMoney(locale: Locale, value: string): string {
  return formatAmount(locale, roundDecimal(value, 0), 0);
}

/** Prefix a plus sign on a positive whole-franc amount. */
export function formatWholeSigned(locale: Locale, value: string): string {
  const rounded = roundDecimal(value, 0);
  if (rounded.startsWith("-") || rounded === "0") {
    return formatWholeMoney(locale, rounded);
  }
  return `+${formatWholeMoney(locale, rounded)}`;
}

/** Group a canonical decimal string the Swiss way, 1'234.50, in every interface language. */
export function formatAmount(_locale: Locale, value: string, minFraction = 2): string {
  const negative = value.startsWith("-");
  const unsigned = negative ? value.slice(1) : value;
  const [intRaw, fracRaw = ""] = unsigned.split(".");
  const intDigits = intRaw.replace(/^0+(?=\d)/, "") || "0";
  let fraction = fracRaw;
  if (fraction.length < minFraction) {
    fraction = fraction.padEnd(minFraction, "0");
  }
  const thousands = "'";
  const decimal = ".";
  const grouped = intDigits.replace(/\B(?=(\d{3})+(?!\d))/g, thousands);
  const body = fraction.length > 0 ? `${grouped}${decimal}${fraction}` : grouped;
  return negative ? `-${body}` : body;
}

export function formatSigned(locale: Locale, value: string): string {
  const rounded = roundDecimal(value, 2);
  if (rounded.startsWith("-") || rounded === "0.00" || rounded === "0") {
    return formatMoney(locale, rounded);
  }
  return `+${formatMoney(locale, rounded)}`;
}

/** Display a ratio as a one-decimal percentage. */
export function formatPercent(locale: Locale, value: string): string {
  const numeric = Number(value);
  if (!Number.isFinite(numeric)) {
    return value;
  }
  return `${formatAmount(locale, numeric.toFixed(1), 1)}%`;
}

const PRICE_SOURCE_KEYS: Record<string, MessageKey> = {
  yahoo: "detail.sources.yahoo",
  fuw: "detail.sources.fuw",
  swissfunddata: "detail.sources.swissfunddata",
  onvista: "detail.sources.onvista",
  manual: "detail.sources.manual",
  coingecko: "detail.sources.coingecko",
  kraken: "detail.sources.kraken",
  binance: "detail.sources.binance",
};

/** Display a stored price-source identifier with a localized provider name. */
export function formatPriceSource(locale: Locale, source: string): string {
  const key = PRICE_SOURCE_KEYS[source];
  return key ? translate(locale, key) : source;
}

/** BCP 47 tag that formats dates and times for each interface language. */
export const DATE_LOCALES: Record<Locale, string> = { de: "de-CH", en: "en-GB" };

export function formatDate(locale: Locale, isoDate: string): string {
  const [year, month, day] = isoDate.split("-").map(Number);
  if (!year || !month || !day) {
    return isoDate;
  }
  const date = new Date(Date.UTC(year, month - 1, day));
  return new Intl.DateTimeFormat(DATE_LOCALES[locale], {
    dateStyle: "medium",
    timeZone: "UTC",
  }).format(date);
}

/** Month and year of an ISO date, such as "February 2029". */
export function formatMonth(locale: Locale, isoDate: string): string {
  return new Intl.DateTimeFormat(DATE_LOCALES[locale], { month: "long", year: "numeric", timeZone: "UTC" }).format(
    new Date(`${isoDate.slice(0, 7)}-01T00:00:00Z`),
  );
}

/** Date and time of a UTC timestamp, on the clock of this device. */
export function formatDateTime(locale: Locale, timestamp: string): string {
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) {
    return timestamp;
  }
  return new Intl.DateTimeFormat(DATE_LOCALES[locale], { dateStyle: "medium", timeStyle: "short" }).format(date);
}

/** File size in megabytes, or in kilobytes below one of them. */
export function formatFileSize(bytes: number): string {
  return bytes < 1_000_000 ? `${Math.ceil(bytes / 1000)} kB` : `${(bytes / 1_000_000).toFixed(1)} MB`;
}

const MONTHS: MessageKey[] = [
  "projection.monthShort1",
  "projection.monthShort2",
  "projection.monthShort3",
  "projection.monthShort4",
  "projection.monthShort5",
  "projection.monthShort6",
  "projection.monthShort7",
  "projection.monthShort8",
  "projection.monthShort9",
  "projection.monthShort10",
  "projection.monthShort11",
  "projection.monthShort12",
];

/** From this length on, the axis below a chart names months instead of days. */
const MONTH_AXIS_DAYS = 120;

/** Date below a chart that runs `from` one day `to` another. */
export function formatAxisDate(locale: Locale, isoDate: string, from: string, to: string): string {
  const [year, month, day] = isoDate.split("-");
  const name = translate(locale, MONTHS[Number(month) - 1]);
  if (daysBetween(from, to) >= MONTH_AXIS_DAYS) {
    return `${name} ${year.slice(-2)}`;
  }
  return locale === "de" ? `${day}.${month}.` : `${Number(day)} ${name}`;
}
