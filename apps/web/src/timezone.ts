import { translate, type Locale } from "./i18n/catalog";
import { DATE_LOCALES, formatDate } from "./i18n/format";

/** Zone the server dates snapshots in when it reports none. */
export const DEFAULT_SNAPSHOT_TIMEZONE = "Europe/Zurich";

/**
 * Short name of an IANA time zone at a given instant, in the interface language.
 *
 * In German, `Europe/Zurich` is "MEZ" in winter and "MESZ" in summer. A zone
 * without an abbreviation in the language gets its UTC offset, such as "GMT-4". A name the
 * browser does not know is returned unchanged.
 */
export function timezoneAbbreviation(
  locale: Locale,
  timezone?: string | null,
  at: Date = new Date(),
): string {
  const zone = timezone?.trim() || DEFAULT_SNAPSHOT_TIMEZONE;
  try {
    const parts = new Intl.DateTimeFormat(DATE_LOCALES[locale], { timeZone: zone, timeZoneName: "short" }).formatToParts(at);
    return parts.find((part) => part.type === "timeZoneName")?.value ?? zone;
  } catch {
    return zone;
  }
}

/**
 * Calendar date, as `YYYY-MM-DD`, that a clock in `timezone` shows at a given instant.
 *
 * Without a zone, or with one the browser does not know, this is the date
 * on the device's own clock.
 */
export function dateInTimezone(timezone?: string | null, at: Date = new Date()): string {
  const zone = timezone?.trim() || undefined;
  try {
    return isoDateParts(at, zone);
  } catch {
    return isoDateParts(at, undefined);
  }
}

/** Today's date on the device's own clock, as `YYYY-MM-DD`. */
export function todayLocalIso(at: Date = new Date()): string {
  return dateInTimezone(null, at);
}

/** Date of an ISO timestamp in `Europe/Zurich`, or the word for today. */
export function formatZurichDay(locale: Locale, iso: string, now: Date = new Date()): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  const day = dateInTimezone(DEFAULT_SNAPSHOT_TIMEZONE, date);
  return day === dateInTimezone(DEFAULT_SNAPSHOT_TIMEZONE, now)
    ? translate(locale, "common.today")
    : formatDate(locale, day);
}

/** Clock time of an ISO timestamp in `Europe/Zurich`, as `HH:MM`. */
export function formatZurichClock(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) {
    return iso;
  }
  return new Intl.DateTimeFormat("de-CH", {
    timeZone: DEFAULT_SNAPSHOT_TIMEZONE,
    hour: "2-digit",
    minute: "2-digit",
    hour12: false,
  }).format(date);
}

function isoDateParts(at: Date, timeZone: string | undefined): string {
  const parts = new Intl.DateTimeFormat("en-CA", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).formatToParts(at);
  const pick = (type: string) => parts.find((part) => part.type === type)?.value ?? "";
  return `${pick("year")}-${pick("month")}-${pick("day")}`;
}
