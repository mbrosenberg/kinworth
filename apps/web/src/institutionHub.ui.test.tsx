import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";

import { EmptyState } from "./components/EmptyState";
import {
  CoinForm,
  DEFAULT_COST_CURRENCY,
  ManualPriceForm,
  newCoinFields,
} from "./components/HubCryptoWallet";
import { InstitutionHub } from "./components/InstitutionHub";
import { accountValue, displayAmount, isAmount, isCurrencyCode, liveConversion, normalizeAmount } from "./components/hubFormat";
import { I18nProvider } from "./i18n";
import { de } from "./i18n/de";
import { todayLocalIso } from "./timezone";
import type { AccountSnapshot, CashLine, CryptoRow, FamilyMember, InstitutionView } from "./types";

const members: FamilyMember[] = [
  { id: 1, name: "Person A", kind: "person", sortOrder: 1 },
  { id: 2, name: "Person B", kind: "person", sortOrder: 2 },
  { id: 3, name: "Joint", kind: "joint", sortOrder: 3 },
];

function renderHub(
  institutions: InstitutionView[],
  accounts: AccountSnapshot[],
  crypto: CryptoRow[] = [],
): string {
  return renderToStaticMarkup(
    createElement(I18nProvider, { initial: "de" },
      createElement(InstitutionHub, {
        institutions,
        accounts,
        crypto,
        members,
        pending: false,
        onCreateInstitution: () => undefined,
        onRenameInstitution: () => undefined,
        onPreviewInstitutionDelete: async () => emptyImpact(),
        onDeleteInstitution: () => undefined,
        onCreateAccount: () => undefined,
        onUpdateAccount: () => undefined,
        onSaveCash: () => undefined,
        onSavePillar2Entry: () => undefined,
        onDeletePillar2Entry: () => undefined,
        onSaveCashEntry: () => undefined,
        onDeleteCashEntry: () => undefined,
        onPreviewAccountDelete: async () => emptyImpact(),
        onDeleteAccount: () => undefined,
        onImport: () => undefined,
        onOpenPositions: () => undefined,
        onCreateCoin: () => undefined,
        onUpdateCoin: () => undefined,
        onDeleteCoin: () => undefined,
        onSaveCoinPrice: () => undefined,
        onClearCoinPrice: () => undefined,
      }),
    ),
  );
}

/** Markup of one account row, from its name to the next account name or the end. */
function rowMarkup(html: string, name: string, nextName?: string): string {
  const start = html.indexOf(name);
  assert.ok(start >= 0, `row ${name} is rendered`);
  const end = nextName ? html.indexOf(nextName, start + name.length) : html.length;
  assert.ok(end > start);
  return html.slice(start, end);
}

function count(html: string, needle: string): number {
  return html.split(needle).length - 1;
}

function escaped(text: string): RegExp {
  return new RegExp(text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
}

describe("institution hub", () => {
  it("shows the empty German start state", () => {
    const html = renderHub([], []);
    assert.match(html, new RegExp(de.hub.emptyTitle));
    assert.match(html, escaped(de.hub.emptyAction));
    assert.doesNotMatch(html, /NaN/);
  });

  it("groups cash accounts and depots under one institution", () => {
    const html = renderHub(
      [{ id: 1, name: "Broker Beta", sortOrder: 1 }],
      [
        cashAccount("Joint cash", "Broker Beta", 1, "free_assets", [line("CHF", "25000", "25000")]),
        depotAccount("Free depot", "Broker Beta", 1, "pillar3a", "40000", []),
      ],
    );
    assert.match(html, /Broker Beta/);
    assert.match(html, /Joint cash/);
    assert.match(html, /Free depot/);
    assert.match(html, new RegExp(de.accounts.free));
    assert.match(html, new RegExp(de.accounts.pillar));
    assert.match(html, new RegExp(de.hub.importCsv));
    assert.match(html, /value="25000"/);
    assert.match(html, /65&#x27;000\.00/);
    assert.doesNotMatch(html, /NaN/);
  });

  it("labels bank accounts and depots with any of the three pillars", () => {
    const html = renderHub(
      [{ id: 1, name: "Bank Alpha", sortOrder: 1 }],
      [
        cashAccount("Pillar 3a account", "Bank Alpha", 1, "pillar3a", [line("CHF", "7000", "7000")]),
        cashAccount("Vested benefits", "Bank Alpha", 1, "pillar2", [line("CHF", "30000", "30000")]),
        depotAccount("Pension depot", "Bank Alpha", 1, "pillar2", "500", []),
        cashAccount("Legacy account", "Bank Alpha", 1, "cash", [line("CHF", "10", "10")]),
      ],
    );
    const bank3a = rowMarkup(html, "Pillar 3a account", "Vested benefits");
    assert.match(bank3a, new RegExp(`>${de.hub.cashKind}<`));
    assert.match(bank3a, new RegExp(`>${de.accounts.pillar}<`));
    const bank2 = rowMarkup(html, "Vested benefits", "Pension depot");
    assert.match(bank2, new RegExp(`>${de.hub.cashKind}<`));
    assert.match(bank2, new RegExp(`>${de.pillars.pillar2Title}<`));
    assert.match(bank2, escaped(de.hub.pillar2Years));
    assert.match(bank2, escaped(de.hub.pillar2Year));
    assert.match(bank2, escaped(de.hub.pillar2Value));
    const depot2 = rowMarkup(html, "Pension depot", "Legacy account");
    assert.match(depot2, new RegExp(`>${de.hub.depotKind}<`));
    assert.match(depot2, new RegExp(`>${de.pillars.pillar2Title}<`));
    const legacy = rowMarkup(html, "Legacy account");
    assert.match(legacy, new RegExp(`>${de.accounts.free}<`));
  });

  it("shows every cash currency as its own editable row on bank accounts and depots", () => {
    const lines = [
      line("CHF", "1000", "1000"),
      line("EUR", "300", "285"),
      line("GBP", "400", null),
      line("USD", "200", "180"),
    ];
    const html = renderHub(
      [{ id: 1, name: "Broker Beta", sortOrder: 1 }],
      [
        depotAccount("Pillar depot", "Broker Beta", 1, "pillar3a", "5000", lines),
        cashAccount("Travel account", "Broker Beta", 1, "free_assets", lines.slice(0, 2)),
        cashAccount("New account", "Broker Beta", 1, "free_assets", []),
      ],
    );
    const depot = rowMarkup(html, "Pillar depot", "Travel account");
    for (const entry of lines) {
      assert.match(depot, new RegExp(`>${entry.currency}<`));
      assert.match(depot, new RegExp(`value="${entry.amount}"`));
      assert.match(depot, escaped(de.hub.saveBalance.replace("{currency}", entry.currency)));
      assert.match(depot, escaped(de.hub.removeCurrency.replace("{currency}", entry.currency)));
    }
    // Foreign currencies show the CHF value, or say that the rate is missing.
    assert.match(depot, escaped(de.hub.converted.replace("{amount}", "285.00")));
    assert.match(depot, escaped(de.hub.converted.replace("{amount}", "180.00")));
    assert.equal(count(depot, de.hub.missingFx), 1);
    // A depot keeps its statement import and positions beside the cash rows.
    assert.match(depot, escaped(de.hub.addCurrency));
    assert.match(depot, new RegExp(`>${de.hub.importCsv}<`));
    assert.match(depot, new RegExp(`>${de.hub.positions}<`));
    // 5000 invested + 1000 + 285 + 180; the line without a rate is left out.
    assert.match(depot, /6&#x27;465\.00/);

    const bank = rowMarkup(html, "Travel account", "New account");
    assert.match(bank, /value="1000"/);
    assert.match(bank, /value="300"/);
    assert.match(bank, escaped(de.hub.addCurrency));
    assert.doesNotMatch(bank, new RegExp(`>${de.hub.importCsv}<`));

    // A bank account without a balance still offers a CHF row to type into.
    const fresh = rowMarkup(html, "New account");
    assert.match(fresh, />CHF</);
    assert.match(fresh, /value="0"/);
    assert.doesNotMatch(fresh, escaped(de.hub.removeCurrency.replace("{currency}", "CHF")));
    assert.doesNotMatch(html, /NaN/);
  });

  it("lists crypto wallets with their coins inside the institution", () => {
    const html = renderHub(
      [{ id: 1, name: "Hardware Vault", sortOrder: 1 }],
      [
        walletAccount("Cold wallet", "Hardware Vault", 1, 2, "37000"),
        walletAccount("Empty wallet", "Hardware Vault", 1, 1, "0"),
      ],
      [
        coin(1, "BTC", "Bitcoin", "Cold wallet", "0.5", "25000"),
        coin(2, "ETH", "Ethereum", "Cold wallet", "4", "12000"),
        coin(3, "SOL", "Solana", "Other wallet", "9", null),
      ],
    );
    const wallet = rowMarkup(html, "Cold wallet", "Empty wallet");
    assert.match(wallet, new RegExp(`>${de.hub.walletKind}<`));
    assert.match(wallet, new RegExp(`>${de.manage.personB}<`));
    assert.match(wallet, /37&#x27;000\.00/);
    assert.match(wallet, /BTC/);
    assert.match(wallet, /Bitcoin/);
    assert.match(wallet, /0\.5 BTC/);
    assert.match(wallet, /25&#x27;000\.00/);
    assert.match(wallet, /Ethereum/);
    assert.match(wallet, /12&#x27;000\.00/);
    assert.match(wallet, escaped(de.hub.editCoin.replace("{symbol}", "BTC")));
    assert.match(wallet, escaped(de.hub.deleteCoin.replace("{symbol}", "ETH")));
    assert.match(wallet, escaped(de.hub.addCoin));
    assert.match(wallet, new RegExp(`aria-label="${de.hub.edit}"`));
    assert.match(wallet, new RegExp(`aria-label="${de.hub.delete}"`));
    // A wallet holds coins, so it has no cash rows and no statement import.
    assert.doesNotMatch(wallet, escaped(de.hub.addCurrency));
    assert.doesNotMatch(wallet, new RegExp(`>${de.hub.importCsv}<`));
    // Coins of another wallet stay out of this one.
    assert.doesNotMatch(html, /Solana/);

    const emptyWallet = rowMarkup(html, "Empty wallet");
    assert.match(emptyWallet, new RegExp(de.hub.noCoins));
    assert.match(emptyWallet, escaped(de.hub.addCoin));
    assert.doesNotMatch(html, /NaN/);
  });

  it("asks only for the coin when adding one, with the cost in CHF by default", () => {
    assert.equal(DEFAULT_COST_CURRENCY, "CHF");
    const html = renderToStaticMarkup(
      createElement(I18nProvider, { initial: "de" },
        createElement(CoinForm, {
          title: de.hub.addCoinTitle,
          initial: newCoinFields("Cold wallet"),
          pending: false,
          onSubmit: () => undefined,
          onCancel: () => undefined,
        }),
      ),
    );
    for (const label of [
      de.hub.coinSymbol,
      de.hub.coinName,
      de.hub.coinQuantity,
      de.hub.coinAvgBuy,
      de.hub.coinCostCurrency,
    ]) {
      assert.ok(html.includes(`>${label}<`), `field ${label}`);
    }
    assert.equal(count(html, "<input"), 5);
    assert.match(html, /value="CHF"/);
    // The wallet already names institution and owner, so the form has no select for them.
    assert.equal(count(html, "<select"), 0);
  });

  it("lets an existing coin move to another wallet", () => {
    const wallets = [
      walletAccount("Cold wallet", "Hardware Vault", 1, 2, "0"),
      walletAccount("Spot wallet", "Exchange Gamma", 2, 1, "0"),
    ];
    const html = renderToStaticMarkup(
      createElement(I18nProvider, { initial: "de" },
        createElement(CoinForm, {
          title: de.hub.editCoinTitle.replace("{symbol}", "BTC"),
          initial: { ...newCoinFields("Cold wallet"), symbol: "BTC", quantity: "0.5" },
          wallets,
          members,
          pending: false,
          onSubmit: () => undefined,
          onCancel: () => undefined,
        }),
      ),
    );
    assert.ok(html.includes(`>${de.hub.coinWallet}<`));
    assert.match(html, /<option value="Cold wallet" selected="">Hardware Vault · Cold wallet · Person B<\/option>/);
    assert.match(html, /<option value="Spot wallet">Exchange Gamma · Spot wallet · Person A<\/option>/);
  });

  it("dates a new manual coin price today and offers to clear an active override", () => {
    const renderPrice = (row: CryptoRow) =>
      renderToStaticMarkup(
        createElement(I18nProvider, { initial: "de" },
          createElement(ManualPriceForm, {
            coin: row,
            pending: false,
            onSave: () => undefined,
            onClear: () => undefined,
          }),
        ),
      );
    const automatic = renderPrice({
      ...coin(1, "BTC", "Bitcoin", "Cold wallet", "0.5", "25000"),
      priceSource: "coingecko",
    });
    assert.ok(automatic.includes('type="date"'));
    assert.ok(automatic.includes(`value="${todayLocalIso()}"`), "a new manual price is dated today");
    assert.equal(automatic.includes(de.detailPrice.overrideActive), false);
    assert.equal(automatic.includes(`>${de.detailPrice.clear}<`), false);
    assert.ok(automatic.includes(`>${de.detailPrice.save}<`));

    const manual = renderPrice({
      ...coin(1, "BTC", "Bitcoin", "Cold wallet", "0.5", "25000"),
      price: "50000",
      priceCurrency: "USD",
      priceAsOf: "2024-06-01",
      priceSource: "manual",
    });
    assert.ok(manual.includes(de.detailPrice.overrideActive));
    assert.ok(manual.includes(`>${de.detailPrice.clear}<`));
    assert.ok(manual.includes('value="2024-06-01"'), "editing an override keeps its date");
    assert.ok(manual.includes('value="50000"'));
    assert.ok(manual.includes('value="USD"'));
  });

  it("lists annual Pillar 2 values newest first with a Stand badge", () => {
    const account = {
      ...cashAccount("Vested benefits", "Bank Alpha", 1, "pillar2", [line("CHF", "30000", "30000")]),
      cashTotalBase: "32000",
      latestPillar2Year: 2026,
      pillar2Entries: [
        { year: 2024, valueChf: "25000", updatedAt: "2024-12-31T00:00:00Z" },
        { year: 2026, valueChf: "32000", updatedAt: "2026-06-01T00:00:00Z" },
        { year: 2025, valueChf: "28000", updatedAt: "2025-12-31T00:00:00Z" },
      ],
    };
    const html = renderHub([{ id: 1, name: "Bank Alpha", sortOrder: 1 }], [account]);
    const row = rowMarkup(html, "Vested benefits");
    assert.match(row, escaped(de.hub.pillar2Years));
    assert.match(row, /Stand: 2026/);
    const newest = row.indexOf("2026");
    const middle = row.indexOf("2025");
    const oldest = row.indexOf("2024");
    assert.ok(newest >= 0 && middle > newest && oldest > middle);
    assert.doesNotMatch(row, /value="30000"/);
  });

  it("values each account kind from its own holdings", () => {
    assert.equal(accountValue(cashAccount("A", "B", 1, "free_assets", [line("CHF", "10", "10")])), "10");
    assert.equal(accountValue(depotAccount("A", "B", 1, "pillar2", "40", [line("CHF", "2", "2")])), "42");
    assert.equal(accountValue(walletAccount("A", "B", 1, 1, "7")), "7");
    assert.equal(accountValue({ ...walletAccount("A", "B", 1, 1, "7"), marketValue: null }), null);
  });

  it("prefills stored cash amounts with a de-CH decimal point", () => {
    const html = renderHub(
      [{ id: 1, name: "Broker Beta", sortOrder: 1 }],
      [cashAccount("Travel account", "Broker Beta", 1, "free_assets", [line("CHF", "1500.50", "1500.50")])],
    );
    assert.match(html, /value="1500.50"/);
    assert.doesNotMatch(html, /value="1500,50"/);
  });

  it("checks typed cash input before it is sent", () => {
    assert.equal(displayAmount("1500.50"), "1500.50");
    assert.equal(displayAmount("0.00018338"), "0.00018338");
    assert.equal(normalizeAmount(" 1'500,50 "), "1500.50");
    assert.equal(normalizeAmount("1500.50"), "1500.50");
    assert.equal(isAmount("1500,50"), true);
    assert.equal(isAmount("0"), true);
    assert.equal(isAmount("12abc"), false);
    assert.equal(isAmount(""), false);
    assert.equal(isCurrencyCode("eur"), true);
    assert.equal(isCurrencyCode("EURO"), false);
    assert.equal(isCurrencyCode("E1R"), false);
    assert.equal(liveConversion("200", "USD", { CHF: 1, USD: 0.9 }), "180.00");
    assert.equal(liveConversion("200", "GBP", { CHF: 1 }), null);
    assert.equal(liveConversion("abc", "USD", { USD: 0.9 }), null);
  });

  it("renders a dashboard empty state without NaN totals", () => {
    const html = renderToStaticMarkup(
      createElement(I18nProvider, { initial: "de" },
        createElement(EmptyState, { kind: "ledger", canEdit: true, onCreate: () => undefined }),
      ),
    );
    assert.match(html, new RegExp(de.hub.emptyTitle));
    assert.match(html, escaped(de.hub.emptyAction));
    assert.doesNotMatch(html, /NaN/);
  });
});

function line(currency: string, amount: string, amountBase: string | null): CashLine {
  return {
    currency,
    amount,
    amountBase,
    updatedAt: "2024-06-01T00:00:00Z",
    missingFx: amountBase === null,
  };
}

function sumBase(lines: CashLine[]): string {
  return String(lines.reduce((sum, entry) => sum + Number(entry.amountBase ?? "0"), 0));
}

function cashAccount(
  name: string,
  institution: string,
  institutionId: number,
  category: string,
  cashLines: CashLine[],
): AccountSnapshot {
  return {
    key: name,
    kind: "cash",
    name,
    cashBalanceChf: cashLines.find((entry) => entry.currency === "CHF")?.amount ?? "0",
    cashUpdatedAt: "2024-06-01T00:00:00Z",
    investedCost: "0",
    marketValue: "0",
    unrealizedPnl: "0",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 0,
    pricesComplete: true,
    cashLines,
    cashTotalBase: sumBase(cashLines),
    ownerId: 3,
    institution,
    institutionId,
    category,
  };
}

function depotAccount(
  name: string,
  institution: string,
  institutionId: number,
  category: string,
  value: string,
  cashLines: CashLine[],
): AccountSnapshot {
  return {
    key: name,
    kind: "broker",
    name,
    cashBalanceChf: cashLines.find((entry) => entry.currency === "CHF")?.amount ?? "0",
    cashUpdatedAt: null,
    investedCost: value,
    marketValue: value,
    unrealizedPnl: "0",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 1,
    pricesComplete: true,
    cashLines,
    cashTotalBase: sumBase(cashLines),
    ownerId: 1,
    institution,
    institutionId,
    category,
  };
}

function walletAccount(
  name: string,
  institution: string,
  institutionId: number,
  ownerId: number,
  value: string,
): AccountSnapshot {
  return {
    key: name,
    kind: "crypto",
    name,
    cashBalanceChf: "0",
    cashUpdatedAt: null,
    investedCost: "0",
    marketValue: value,
    unrealizedPnl: "0",
    realizedPnl: "0",
    dividends: "0",
    interest: "0",
    transactionCount: 0,
    pricesComplete: true,
    cashLines: [],
    cashTotalBase: "0",
    ownerId,
    institution,
    institutionId,
    category: "free_assets",
  };
}

function coin(
  id: number,
  symbol: string,
  name: string,
  accountKey: string,
  quantity: string,
  marketValue: string | null,
): CryptoRow {
  return {
    id,
    symbol,
    name,
    walletLabel: accountKey,
    accountKey,
    quantity,
    avgBuyPrice: null,
    costCurrency: null,
    costBasis: null,
    price: marketValue === null ? null : "1",
    priceCurrency: marketValue === null ? null : "CHF",
    priceAsOf: marketValue === null ? null : "2024-06-01",
    priceSource: marketValue === null ? null : "manual",
    marketValue,
    unrealizedPnl: null,
    missingPrice: marketValue === null,
    missingFx: false,
    ownerId: 1,
    institution: "Hardware Vault",
  };
}

function emptyImpact() {
  return {
    kind: "account",
    name: "Sample",
    accountCount: 1,
    transactionCount: 0,
    positionCount: 0,
    cashBalanceCount: 0,
    importBatchCount: 0,
    cryptoHoldingCount: 0,
  };
}
