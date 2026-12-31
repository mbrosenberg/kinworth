import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { createPreviewClient } from "./preview";

describe("a coin in the preview", () => {
  it("shows its cost in the price currency only when it was entered in that currency", async () => {
    const client = createPreviewClient();
    const detail = async (symbol: string) => {
      const row = (await client.loadDashboard(null)).crypto.find((coin) => coin.symbol === symbol);
      assert.ok(row);
      const { nativeCurrency, avgCostNative, costBasisNative } = await client.getPositionDetail({
        kind: "crypto",
        accountKey: row.accountKey,
        instrument: String(row.id),
      });
      return { nativeCurrency, avgCostNative, costBasisNative };
    };
    const known = { avgCostNative: "50000", costBasisNative: "100000" };
    const unknown = { avgCostNative: null, costBasisNative: null };

    // Without a price, the coin is in the currency of its cost, which is CHF by default.
    const coin = { quantity: "2", avgBuyPrice: "50000", accountKey: "Spot Wallet" };
    await client.createCrypto({ ...coin, symbol: "AAA" });
    await client.createCrypto({ ...coin, symbol: "BBB", costCurrency: "USD" });
    assert.deepEqual(await detail("AAA"), { nativeCurrency: "CHF", ...known });
    assert.deepEqual(await detail("BBB"), { nativeCurrency: "USD", ...known });

    await client.setCryptoPrice("AAA", "60000", "USD", "2024-06-01");
    await client.setCryptoPrice("BBB", "60000", "USD", "2024-06-01");
    assert.deepEqual(await detail("AAA"), { nativeCurrency: "USD", ...unknown });
    assert.deepEqual(await detail("BBB"), { nativeCurrency: "USD", ...known });
  });
});
