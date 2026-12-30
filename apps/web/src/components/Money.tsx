import { useI18n } from "../i18n";
import { formatMoney, formatSigned, formatWholeMoney, formatWholeSigned } from "../i18n/format";

export function Money({
  value,
  signed = false,
  whole = false,
  withCurrency = false,
  className = "",
}: {
  value: string | null;
  signed?: boolean;
  whole?: boolean;
  withCurrency?: boolean;
  className?: string;
}) {
  const { t, locale } = useI18n();
  if (value === null) {
    return <span className={`italic text-muted ${className}`}>{t("common.notAvailable")}</span>;
  }
  const text = whole
    ? signed
      ? formatWholeSigned(locale, value)
      : formatWholeMoney(locale, value)
    : signed
      ? formatSigned(locale, value)
      : formatMoney(locale, value);
  return (
    <span className={`${tone(value, signed)} ${className}`}>
      {withCurrency ? `${t("common.chf")} ${text}` : text}
    </span>
  );
}

function tone(value: string, signed: boolean): string {
  if (!signed || value === "0") {
    return signed && value === "0" ? "text-muted" : "text-ink";
  }
  return value.startsWith("-") ? "text-clay" : "text-pine";
}
