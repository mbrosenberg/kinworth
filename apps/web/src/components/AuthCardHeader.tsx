import { useI18n } from "../i18n";
import { LanguageToggle } from "./LanguageToggle";
import { Logo } from "./Logo";
import { ThemeToggle } from "./ThemeToggle";

/** Name, language, and appearance at the top of every card shown before the ledger opens. */
export function AuthCardHeader() {
  const { t } = useI18n();
  return (
    <div className="mb-6">
      <div className="flex items-center gap-3">
        <Logo className="size-11" />
        <div>
          <p className="font-serif text-2xl leading-tight tracking-tight text-ink">{t("app.title")}</p>
          <p className="text-xs text-muted">{t("auth.tagline")}</p>
        </div>
      </div>
      <div className="mt-4 flex flex-wrap items-center justify-between gap-2">
        <LanguageToggle />
        <ThemeToggle />
      </div>
    </div>
  );
}
