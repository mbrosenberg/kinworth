import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { addDecimal } from "../decimal";
import {
  formatAmount,
  formatDate,
  formatMoney,
  formatPercent,
  formatPriceSource,
  formatSigned,
  formatWholeMoney,
  formatWholeSigned,
  roundDecimal,
} from "./format";

describe("decimal display", () => {
  it("groups money with Swiss separators and keeps extra precision", () => {
    assert.equal(formatAmount("de", "1050", 2), "1'050.00");
    assert.equal(formatAmount("de", "12345.67", 2), "12'345.67");
    assert.equal(formatAmount("de", "0.00018338", 0), "0.00018338");
    assert.equal(formatAmount("de", "-10.9", 2), "-10.90");
    assert.equal(formatSigned("de", "0"), "0.00");
    assert.equal(formatSigned("de", "0.6"), "+0.60");
    assert.equal(roundDecimal("1582.251834", 2), "1582.25");
    assert.equal(formatMoney("de", "1582.251834"), "1'582.25");
    assert.equal(formatSigned("de", "19.501834"), "+19.50");
    assert.equal(formatPercent("de", "12.5"), "12.5%");
    assert.equal(formatPercent("de", "1234.5"), "1'234.5%");
    assert.equal(formatWholeMoney("de", "248500.40"), "248'500");
    assert.equal(formatWholeMoney("de", "248500.50"), "248'501");
    assert.equal(formatWholeSigned("de", "4800.20"), "+4'800");
  });

  it("formats known price sources in German", () => {
    assert.equal(formatPriceSource("de", "yahoo"), "Yahoo Finance");
    assert.equal(formatPriceSource("de", "fuw"), "Finanz und Wirtschaft");
    assert.equal(formatPriceSource("de", "swissfunddata"), "Swiss Fund Data");
    assert.equal(formatPriceSource("de", "onvista"), "Onvista");
    assert.equal(formatPriceSource("de", "manual"), "Manuell");
    assert.equal(formatPriceSource("de", "custom-feed"), "custom-feed");
  });

  it("adds canonical decimals exactly", () => {
    assert.equal(addDecimal("9.2509", "12"), "21.2509");
    assert.equal(addDecimal("1000", "12.6"), "1012.6");
    assert.equal(addDecimal("-1.5", "1.5"), "0");
  });
});

describe("dates by language", () => {
  it("writes the month in the interface language", () => {
    assert.match(formatDate("de", "2026-03-05"), /5\. M\u00e4rz 2026|05\.03\.2026/);
    assert.equal(formatDate("en", "2026-03-05"), "5 Mar 2026");
  });

  it("groups amounts the Swiss way in both languages", () => {
    assert.equal(formatMoney("en", "1234567.5"), formatMoney("de", "1234567.5"));
  });
});
