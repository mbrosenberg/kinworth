import { createContext, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import { translate, type Locale, type MessageKey } from "./catalog";
import { readLocale, writeLocale } from "./localePreference";

export type { ErrorCode, Locale, MessageKey } from "./catalog";
export {
  accountLabel,
  categoryLabel,
  isErrorCode,
  memberLabel,
  transactionKindLabel,
  translate,
  walletLabel,
} from "./catalog";

interface I18nValue {
  locale: Locale;
  setLocale: (locale: Locale) => void;
  t: (key: MessageKey, vars?: Record<string, string>) => string;
}

/** Looks up a text in the language of the page. */
export type Translate = I18nValue["t"];

const I18nContext = createContext<I18nValue | null>(null);

export function I18nProvider({ children, initial }: { children?: ReactNode; initial?: Locale }) {
  const [locale, setLocaleState] = useState<Locale>(() => initial ?? readLocale());

  useEffect(() => {
    document.documentElement.lang = locale;
    document.title = translate(locale, "app.windowTitle");
  }, [locale]);

  const value = useMemo<I18nValue>(
    () => ({
      locale,
      setLocale: (next) => {
        writeLocale(next);
        setLocaleState(next);
      },
      t: (key, vars) => translate(locale, key, vars),
    }),
    [locale],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}

export function useI18n(): I18nValue {
  const value = useContext(I18nContext);
  if (!value) {
    throw new Error("useI18n must be used inside I18nProvider");
  }
  return value;
}
