import { useI18n } from "../i18n";
import { LOCALE_NAMES, LOCALES } from "../i18n/localePreference";

export function LanguageToggle() {
  const { locale, setLocale, t } = useI18n();
  return (
    <div role="group" aria-label={t("language.label")} className="flex rounded-full bg-sand p-1">
      {LOCALES.map((option) => (
        <button
          key={option}
          type="button"
          lang={option}
          aria-pressed={locale === option}
          onClick={() => setLocale(option)}
          className={`min-h-10 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
            locale === option ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
          }`}
        >
          {LOCALE_NAMES[option]}
        </button>
      ))}
    </div>
  );
}
