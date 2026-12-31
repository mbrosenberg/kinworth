import { useEffect, useState } from "react";

/** A number field that keeps what is typed, such as "1.", until the value changes. */
export function NumberInput({
  id,
  value,
  onChange,
  ariaLabel,
  className = "",
}: {
  id?: string;
  value: number;
  onChange: (value: number) => void;
  ariaLabel?: string;
  className?: string;
}) {
  const [draft, setDraft] = useState(String(roundInput(value)));
  useEffect(() => {
    setDraft(String(roundInput(value)));
  }, [value]);
  return (
    <input
      id={id}
      type="number"
      inputMode="decimal"
      step="any"
      aria-label={ariaLabel}
      value={draft}
      onChange={(event) => {
        const next = event.target.value;
        setDraft(next);
        const parsed = Number(next);
        if (Number.isFinite(parsed)) {
          onChange(parsed);
        }
      }}
      className={`min-h-10 rounded-xl border border-line bg-card px-2 py-1 text-sm text-ink ${className}`}
    />
  );
}

export function roundInput(value: number): number {
  return Math.round(value * 1000) / 1000;
}
