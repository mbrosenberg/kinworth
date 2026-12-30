import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, it } from "node:test";

import { de } from "./de";
import { en } from "./en";
import { resolveLocale } from "./localePreference";
import { accountLabel, transactionKindLabel, translate, walletLabel, type MessageKey } from "./catalog";

function leaves(tree: unknown, prefix = ""): string[] {
  if (typeof tree === "string") {
    return [prefix];
  }
  if (typeof tree !== "object" || tree === null) {
    return [];
  }
  return Object.entries(tree).flatMap(([key, value]) => {
    const path = prefix ? `${prefix}.${key}` : key;
    return leaves(value, path);
  });
}

describe("German catalog", () => {
  it("resolves every key", () => {
    for (const key of leaves(de) as MessageKey[]) {
      assert.ok(translate("de", key).length > 0);
    }
  });

  it("has no key that the dashboard never shows", () => {
    const root = join(import.meta.dirname, "..");
    const source = readdirSync(root, { recursive: true, encoding: "utf8" })
      .filter((file) => /\.tsx?$/.test(file) && !/\.test\.tsx?$/.test(file) && !/i18n.(de|en)\.ts$/.test(file))
      .map((file) => readFileSync(join(root, file), "utf8"))
      .join("\n");
    // Error texts are looked up by the code the server sends.
    const unused = leaves(de).filter((key) => !key.startsWith("errors.") && !source.includes(`"${key}"`));
    assert.deepEqual(unused, []);
  });

  it("keeps the main navigation and cash labels in German", () => {
    assert.equal(de.view.wealth, "Verm\u00f6gen");
    assert.equal(de.view.cashflow, "Geldfluss");
    assert.equal(de.view.mortgage, "Hypothek");
    assert.equal(de.view.planning, "Planung");
    assert.equal(de.history.rangeYtd, "YTD");
    assert.equal(de.history.rangeAll, "Alles");
    assert.equal(de.depot.rangeYtd, "YTD");
    assert.equal(de.depot.rangeMax, "Max");
    assert.equal(de.accounts.free, "Freies Verm\u00f6gen");
    assert.equal(de.accounts.pillar, "S\u00e4ule 3a");
    assert.equal(de.hub.cashKind, "Bankkonto");
    assert.equal(de.manage.joint, "Gemeinsam");
    assert.equal(de.personFilter.all, "Alle");
    assert.equal(de.common.notAvailable, "k. A.");
  });

  it("translates the default crypto wallet and keeps a named wallet", () => {
    assert.equal(walletLabel("de", "Crypto"), de.accounts.crypto);
    assert.equal(walletLabel("de", "Cold wallet"), "Cold wallet");
    // A wallet is an account. Its key is the stored label, with a suffix when the name is taken.
    assert.equal(accountLabel("de", "Crypto", "Crypto"), de.accounts.crypto);
    assert.equal(accountLabel("de", "Crypto"), de.accounts.crypto);
    assert.equal(accountLabel("de", "Crypto (2)", "Crypto"), de.accounts.crypto);
    assert.equal(accountLabel("de", "Cold wallet", "Cold wallet"), "Cold wallet");
    assert.equal(accountLabel("de", "Sample Depot", "Sample Depot"), "Sample Depot");
    assert.equal(accountLabel("de", "Freies", "Sample Brokerage"), "Sample Brokerage");
    assert.equal(accountLabel("de", "Freies"), de.accounts.free);
  });

  it("names every ledger transaction kind in German", () => {
    assert.equal(transactionKindLabel("de", "Buy"), de.detail.kinds.buy);
    assert.equal(transactionKindLabel("de", "Sell"), de.detail.kinds.sell);
    assert.equal(transactionKindLabel("de", "Dividend"), de.detail.kinds.dividend);
    assert.equal(transactionKindLabel("de", "Fx"), de.detail.kinds.fx);
    assert.equal(transactionKindLabel("de", "Interest"), de.detail.kinds.interest);
    assert.equal(transactionKindLabel("de", " buy "), de.detail.kinds.buy);
    assert.equal(transactionKindLabel("de", "Split"), "Split");
    for (const label of Object.values(de.detail.kinds)) {
      assert.doesNotMatch(label, /^(Buy|Sell|Dividend|Fx|Interest)$/);
    }
  });
});

describe("English catalog", () => {
  it("has the same keys and the same placeholders as the German one", () => {
    assert.deepEqual(leaves(en), leaves(de));
    const placeholders = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort();
    for (const key of leaves(de) as MessageKey[]) {
      assert.deepEqual(placeholders(translate("en", key)), placeholders(translate("de", key)), key);
    }
  });

  it("holds no German text", () => {
    // Provider names are proper names and stay as they are.
    const words = leaves(en).filter((key) => !key.startsWith("detail.sources."));
    for (const key of words as MessageKey[]) {
      assert.doesNotMatch(translate("en", key), /[\u00e4\u00f6\u00fc\u00c4\u00d6\u00dc]|\b(und|der|die|das|nicht|Konto)\b/, key);
    }
  });
});

describe("interface language", () => {
  it("prefers the stored choice, then the browser, then English", () => {
    assert.equal(resolveLocale("de", ["en-US"]), "de");
    assert.equal(resolveLocale(null, ["fr-CH", "de-CH", "en"]), "de");
    assert.equal(resolveLocale(null, ["en-GB", "de"]), "en");
    assert.equal(resolveLocale("xx", ["fr-CH"]), "en");
    assert.equal(resolveLocale("toString", []), "en");
  });
});
