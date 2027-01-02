# Prices and history

All totals are in CHF. Every amount keeps its own currency and is converted with the latest known exchange rate.

## Sources

All sources are free and need no key.

| What | Sources, in this order |
| --- | --- |
| Exchange rates | Frankfurter (ECB reference rates), then the ECB itself |
| Ticker for an ISIN | OpenFIGI, then a search at Yahoo Finance |
| Securities | Yahoo Finance, Finanz und Wirtschaft, Swiss Fund Data, Onvista |
| Crypto | CoinGecko, Kraken, Binance, Yahoo Finance |
| Daily closes for the depot history | Yahoo Finance, Frankfurter |
| World index | Yahoo Finance |

Several of these are public web interfaces that were not made for this purpose. They can change or stop at any time, and their terms of use apply to you. A price from the fallback sources is used only when it is at most 45 days old. The value from Finanz und Wirtschaft is used only when the exchange price on the same page confirms it.

Yahoo Finance sometimes repeats one price for a listing, mixes two currencies, or stops a chart. The app then compares the closes with other listings of the same security. It changes the listing only if another one reaches back as far, agrees with the last price known to be right, and is still updated. Otherwise it keeps the closes it has. A move that both listings show counts as real. A single close without a trade that is far away from the closes around it is left out. A ticker you set yourself is tried first and follows the same rules.

The world index of the investment analysis is the fund iShares Core MSCI World (IE00B4L5Y983). It keeps its dividends, so its closes contain them, and its yearly costs are deducted. The closes are fetched together with the historical prices once a depot has a transaction, also when nobody owns the fund. The Amsterdam listing is tried first, then other listings of the same fund if that chart fails or is empty. The listing currency is converted with historical franc rates for the same depot window, even when the household holds no security in that currency. A ledger that already had depot history from before this comparison still receives the missing index closes on the next price update, scheduled refresh, or catch-up after unlock.

## What leaves your server

A request contains the ISIN, ticker, coin, or currency pair that is needed, and it comes from your IP address. Amounts, quantities, names, and accounts are never sent. The server contacts nothing else, apart from your own identity provider or OpenBao if you set them up.

Requests happen when you choose **Update prices** or **Load / update historical prices**, before the daily snapshot, and at the interval you set. If the server missed a snapshot, it catches up right after the ledger is unlocked. The same catch-up also fetches the world index when a depot already has trades and those closes are still missing. The two automatic updates skip a security or coin that already has a price from today. **Update prices** always asks again.

To stay offline, turn off the snapshot and the interval under **Settings → Automation**, and do not use the two buttons.

## Missing and manual prices

If a price is missing, the position says so. The totals leave the position out, and the wealth view says how many are missing. Open the position to:

- set another **ticker**, which stays until you change it. This drops today's automatic price, and the next update asks for the new ticker.
- enter a **price** by hand. It wins over every automatic price until you remove it.

If a fund got a new ISIN, link the old one to the new one in the same place.

If an exchange rate for a debt is missing, the net worth stays empty, because it would be too high otherwise.

## The wealth chart

The chart starts on the first day an amount is known and ends with today. It is computed from what you entered, so a balance you add for an earlier date changes the past as well.

- **Depots** are replayed from their transactions with daily closes. Days before the first close, and days after closes that ended more than five days ago, lie on a straight line between the known prices around them.
- **Bank accounts** hold a balance until the next one. Add older ones under **Earlier balances** in the account, and enter 0 for a time when the account was empty or not open yet.
- **Pillar 2** holds the yearly value until the next year. The value of the current year counts from the day you first entered it. A correction replaces it for that whole time. A pension depot takes no yearly value, because it counts with its positions.
- **Crypto, property, and debt** have no dated values. They come from the daily snapshots, so their past starts with the first snapshot.

Point at the chart, or touch it, to read the values of a day. If an amount is not known on that day, the total is marked as incomplete, and the note under the chart names what is missing. A change over a period compares only complete days.

## Returns

The investment analysis shows two returns for the chosen period. Both contain dividends, and fees and taxes are deducted.

- **Return of the depots** leaves out when money came in or went out (time-weighted). Compare this one with the world index.
- **Your personal return** depends on the time of each payment (money-weighted). It is higher when you bought before the prices went up.

A period longer than a year also shows the return per year. If a depot is younger than the period, the period starts on the day before the first transaction. Bank accounts and crypto have no dated transactions and are not part of the returns.

The asset class of a security is a guess from its name until you set it under **Classify investments**. The yearly costs of a fund (TER) are not fetched, because no free source has them for every fund.

## Gains

- The cost of a position is the average purchase price in CHF at the time of each trade.
- Crypto has one average purchase price without a date. It is converted at today's exchange rate, so the gain leaves out currency effects.
