import type { MessageKey } from "./i18n";
import type { CashflowCategory } from "./types";

export const DEFAULT_EXPENSE_CATEGORIES: CashflowCategory[] = [
  category("housing", "expense", "Housing", "#64748b", 10),
  category("health", "expense", "Health", "#0d9488", 20),
  category("groceries", "expense", "Groceries", "#059669", 40),
  category("mobility", "expense", "Mobility", "#2563eb", 50),
  category("utilities", "expense", "Utilities", "#4f46e5", 60),
  category("subscriptions", "expense", "Subscriptions", "#7c3aed", 70),
  category("leisure", "expense", "Leisure", "#0284c7", 80),
  category("other", "expense", "Other", "#475569", 90),
];

export const DEFAULT_TAX_CATEGORIES: CashflowCategory[] = [
  category("taxes", "tax", "Taxes", "#6366f1", 10),
];

export const DEFAULT_SAVING_CATEGORIES: CashflowCategory[] = [
  category("etf_investments", "saving", "ETF / Investments", "#10b981", 10),
  category("cash_reserves", "saving", "Cash / Reserves", "#0d9488", 20),
  category("pillar_3a", "saving", "Pillar 3a", "#0284c7", 30),
  category("pillar_2", "saving", "Pillar 2", "#4f46e5", 40),
  category("other_saving", "saving", "Other", "#475569", 50),
];

export const CATEGORY_COLORS = [
  "#64748b",
  "#0d9488",
  "#d97706",
  "#059669",
  "#2563eb",
  "#4f46e5",
  "#7c3aed",
  "#0284c7",
  "#10b981",
  "#475569",
];

const LEGACY_CATEGORY_COLORS: Record<string, string> = {
  "#6b7c8a": "#64748b",
  "#7a8f7a": "#0d9488",
  "#8a7a6b": "#d97706",
  "#6b8a7a": "#059669",
  "#7a7a8a": "#2563eb",
  "#8a8470": "#4f46e5",
  "#7a6b8a": "#7c3aed",
  "#6b8a86": "#0284c7",
  "#2f8a77": "#10b981",
  "#7a756c": "#475569",
  "#7a8a6b": "#0284c7",
  "#6b7a8a": "#4f46e5",
};

const CATEGORY_KEYS: Record<string, MessageKey> = {
  housing: "cashflow.categoryHousing",
  health: "cashflow.categoryHealth",
  taxes: "cashflow.categoryTaxes",
  groceries: "cashflow.categoryGroceries",
  mobility: "cashflow.categoryMobility",
  utilities: "cashflow.categoryUtilities",
  subscriptions: "cashflow.categorySubscriptions",
  leisure: "cashflow.categoryLeisure",
  other: "cashflow.categoryOther",
  etf_investments: "cashflow.categoryEtf",
  cash_reserves: "cashflow.categoryCashReserves",
  pillar_3a: "cashflow.categoryPillar3a",
  pillar_2: "cashflow.categoryPillar2",
  other_saving: "cashflow.categoryOtherSaving",
};

export function categoryLabel(
  t: (key: MessageKey) => string,
  slug: string,
  categories: CashflowCategory[] = [],
): string {
  const key = CATEGORY_KEYS[slug];
  if (key) {
    return t(key);
  }
  return categories.find((category) => category.slug === slug)?.name ?? slug;
}

export function displayCategoryColor(color: string): string {
  return LEGACY_CATEGORY_COLORS[color.trim().toLowerCase()] ?? color;
}

export function categoryColor(slug: string, categories: CashflowCategory[] = []): string {
  const stored = categories.find((category) => category.slug === slug)?.color ?? "#475569";
  return displayCategoryColor(stored);
}

export function isCustomCategory(slug: string, categories: CashflowCategory[] = []): boolean {
  const match = categories.find((category) => category.slug === slug);
  return match ? !match.isDefault : !CATEGORY_KEYS[slug];
}

function category(
  slug: string,
  kind: "expense" | "saving" | "tax",
  name: string,
  color: string,
  sortOrder: number,
): CashflowCategory {
  return {
    slug,
    kind,
    name,
    color,
    isDefault: true,
    sortOrder,
    createdAt: "2024-01-01T00:00:00Z",
  };
}
