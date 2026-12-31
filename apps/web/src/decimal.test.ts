import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { addDecimal, divideDecimal, multiplyDecimal, negateDecimal, percentOf, subtractDecimal } from "./decimal";

describe("decimal strings", () => {
  it("adds, subtracts, and negates exactly", () => {
    assert.equal(addDecimal("0.1", "0.2"), "0.3");
    assert.equal(addDecimal("1550", "33.333333333333"), "1583.333333333333");
    assert.equal(addDecimal("-1", "1"), "0");
    assert.equal(subtractDecimal("1234.56", "9300"), "-8065.44");
    assert.equal(subtractDecimal("5", "-0"), "5");
    assert.equal(negateDecimal("0"), "0");
    assert.equal(negateDecimal("-0"), "0");
    assert.equal(negateDecimal("-1234.56"), "1234.56");
  });

  it("multiplies with the first eight decimals of each factor", () => {
    assert.equal(multiplyDecimal("1234.56", "3"), "3703.68");
    assert.equal(multiplyDecimal("-1234.56", "-7"), "8641.92");
    assert.equal(multiplyDecimal("1550", "33.333333333333"), "51666.6666615");
    assert.equal(multiplyDecimal("0.123456789", "3"), "0.37037034");
    assert.equal(multiplyDecimal("-0.1234567891", "0"), "0");
  });

  it("cuts a quotient off after eight decimals instead of rounding it", () => {
    assert.equal(divideDecimal("1550", "3"), "516.66666666");
    assert.equal(divideDecimal("-1550", "3"), "-516.66666666");
    assert.equal(divideDecimal("1234.56", "-7"), "-176.36571428");
    assert.equal(divideDecimal("0", "3"), "0");
    assert.throws(() => divideDecimal("1", "0"), RangeError);
  });

  it("cuts a percentage off after the requested decimals", () => {
    assert.equal(percentOf("1550", "9300", 6), "16.666666");
    assert.equal(percentOf("1550", "9300", 8), "16.66666666");
    assert.equal(percentOf("-1234.56", "-7", 6), "17636.571428");
    assert.equal(percentOf("-1", "3", 8), "-33.33333333");
    assert.equal(percentOf("0.123456789", "3", 6), "4.1152");
    assert.equal(percentOf("0.123456789", "3", 8), "4.115226");
    assert.equal(percentOf("5", "0", 6), "0");
    assert.equal(percentOf("5", "0.00", 8), "0");
  });
});
