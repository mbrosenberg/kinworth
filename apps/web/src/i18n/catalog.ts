import { DEFAULT_CRYPTO_WALLET, PILLAR_3A_ACCOUNT, FREE_ASSETS_ACCOUNT } from "../types";
import { de, type Messages } from "./de";
import { en } from "./en";

const CATALOGS = { de, en } satisfies Record<string, Messages>;

export type Locale = keyof typeof CATALOGS;

type LeafPaths<T, P extends string = ""> = T extends string
  ? P
  : {
      [K in keyof T & string]: LeafPaths<T[K], P extends "" ? K : `${P}.${K}`>;
    }[keyof T & string];

export type MessageKey = LeafPaths<Messages>;
export type ErrorCode = keyof Messages["errors"];

export function isErrorCode(code: string): code is ErrorCode {
  return Object.prototype.hasOwnProperty.call(de.errors, code);
}

export function translate(locale: Locale, key: MessageKey, vars?: Record<string, string>): string {
  const parts = key.split(".");
  let node: unknown = CATALOGS[locale];
  for (const part of parts) {
    if (typeof node !== "object" || node === null || !(part in node)) {
      throw new Error(`Missing message: ${key}`);
    }
    node = (node as Record<string, unknown>)[part];
  }
  if (typeof node !== "string") {
    throw new Error(`Missing message: ${key}`);
  }
  if (!vars) {
    return node;
  }
  return node.replace(/\{(\w+)\}/g, (_, name: string) => vars[name] ?? "");
}

export function memberLabel(locale: Locale, name: string): string {
  if (name === "Person A") {
    return translate(locale, "manage.personA");
  }
  if (name === "Person B") {
    return translate(locale, "manage.personB");
  }
  if (name === "Joint") {
    return translate(locale, "manage.joint");
  }
  return name;
}

export function accountLabel(locale: Locale, key: string, name?: string): string {
  const display = name?.trim();
  if (display && display !== key) {
    // A crypto wallet is an account. One that kept the default wallet name is shown translated.
    return walletLabel(locale, display);
  }
  if (key === FREE_ASSETS_ACCOUNT) {
    return translate(locale, "accounts.free");
  }
  if (key === PILLAR_3A_ACCOUNT) {
    return translate(locale, "accounts.pillar");
  }
  return walletLabel(locale, display ?? key);
}

/** Screen name of a crypto wallet. The default wallet is translated; a named one is shown as entered. */
export function walletLabel(locale: Locale, wallet: string): string {
  return wallet === DEFAULT_CRYPTO_WALLET ? translate(locale, "accounts.crypto") : wallet;
}

const TRANSACTION_KIND_KEYS: Record<string, MessageKey> = {
  buy: "detail.kinds.buy",
  sell: "detail.kinds.sell",
  dividend: "detail.kinds.dividend",
  fx: "detail.kinds.fx",
  interest: "detail.kinds.interest",
};

/** Screen name of a ledger transaction kind such as `Buy`. An unknown kind is shown as stored. */
export function transactionKindLabel(locale: Locale, kind: string): string {
  const key = TRANSACTION_KIND_KEYS[kind.trim().toLowerCase()];
  return key ? translate(locale, key) : kind;
}

/** Label of the pillar stored in an account's category. */
export function categoryLabel(locale: Locale, category: string | undefined): string {
  if (category === "pillar3a") {
    return translate(locale, "accounts.pillar");
  }
  if (category === "pillar2") {
    return translate(locale, "accounts.pillar2");
  }
  return translate(locale, "accounts.free");
}
