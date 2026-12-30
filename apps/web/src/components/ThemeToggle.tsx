import { useI18n } from "../i18n";
import { useTheme } from "../theme";

export function ThemeToggle() {
  const { t } = useI18n();
  const { theme, setTheme } = useTheme();
  return (
    <div role="group" aria-label={t("theme.label")} className="flex rounded-full bg-sand p-1">
      <button
        type="button"
        aria-pressed={theme === "light"}
        onClick={() => setTheme("light")}
        className={`min-h-10 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
          theme === "light" ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
        }`}
      >
        {t("theme.light")}
      </button>
      <button
        type="button"
        aria-pressed={theme === "dark"}
        onClick={() => setTheme("dark")}
        className={`min-h-10 rounded-full px-3 py-1 text-xs font-semibold tracking-wide transition ${
          theme === "dark" ? "bg-card text-ink shadow-sm" : "text-muted hover:text-ink"
        }`}
      >
        {t("theme.dark")}
      </button>
    </div>
  );
}
