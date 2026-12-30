import type { Locale } from "./catalog";

export const LOCALE_STORAGE_KEY = "kinworth-language";

/** Languages the interface offers, each under its own name. */
export const LOCALE_NAMES: Record<Locale, string> = { de: "Deutsch", en: "English" };

export const LOCALES = Object.keys(LOCALE_NAMES) as Locale[];

function isLocale(value: string | null | undefined): value is Locale {
  return value != null && Object.hasOwn(LOCALE_NAMES, value);
}

/** A stored choice wins. Otherwise the first browser language the app speaks, or English. */
export function resolveLocale(stored: string | null | undefined, languages: readonly string[]): Locale {
  if (isLocale(stored)) {
    return stored;
  }
  return languages.map((tag) => tag.toLowerCase().split("-")[0]).find(isLocale) ?? "en";
}

export function readLocale(): Locale {
  let stored: string | null = null;
  try {
    stored = localStorage.getItem(LOCALE_STORAGE_KEY);
  } catch {
    // Storage can be blocked. The browser language still applies.
  }
  return resolveLocale(stored, typeof navigator === "undefined" ? [] : navigator.languages);
}

export function writeLocale(locale: Locale): void {
  try {
    localStorage.setItem(LOCALE_STORAGE_KEY, locale);
  } catch {
    // The choice then lasts until the page is reloaded.
  }
}
