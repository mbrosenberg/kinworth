# Import

## Depot transactions

1. Create a depot under **Manage**.
2. Fill in the [Kinworth CSV template](../apps/web/public/depot-template.csv). The import dialog offers it for download as well. Replace the example rows.
3. Import the file into the depot. A preview shows what is new before anything is stored.

If your broker already exports these columns, import its file as it is. The header has to match exactly:

```text
date,type,currency,price,shares,amount,taxes,fees,isin,value,value currency,security name
```

| Column | Content |
| --- | --- |
| `date` | `2024-01-31` or `31.1.2024`, always with four digits for the year and not in the future |
| `type` | `Buy`, `Sell`, `Dividend`, `Intr` for interest, or `Fx` for a currency exchange |
| `currency` | Currency of the trade |
| `price` | Price per share. For a dividend or interest, repeat the amount. |
| `shares` | Quantity. Leave it empty for a dividend or interest. |
| `amount` | Total in the currency of the trade, before taxes and fees |
| `taxes`, `fees` | In the currency of the trade, or empty |
| `isin` | Required for `Buy`, `Sell`, and `Dividend` |
| `value` | Total in `value currency` after taxes and fees, negative for a sale |
| `value currency` | `CHF`. With another currency, the cost and the gain stay unknown. |
| `security name` | Required in every row |

- Separate the columns with commas, or with semicolons when you use decimal commas. Amounts can be `10'000.00` or `10000,00`.
- A row of another type, such as `Transfer`, is skipped and listed. Any other faulty row stops the whole import.
- The file has no deposits or withdrawals. Enter the cash balance by hand.

**Largest number.** Amounts, shares, and prices above 1,000,000,000,000 are refused, here and everywhere else in Kinworth.

**Duplicates.** You can import overlapping files. A row counts as known when the depot, the date, the type, the amounts, and the ISIN match. A new fund name does not matter. If a file contains the same trade twice, both are kept.

## Net worth of earlier years

Under **Wealth → History & monthly update → Import history (CSV)** you can add totals from the time before Kinworth. One row is one date:

```text
date,free_assets,pillar_3a,pillar_2
2022-12-31,50000,14000,80000
```

or only `date,total_net_worth`. Two more columns are optional: `owner` with the name of a person, and `note`. Dates have the same two forms as above. A row with a two-digit year or a date in the future is skipped. The result says how many rows were skipped because they could not be read.

The [export](export.md) writes transactions and net worth in these formats, so both files can be imported again.

## Another format

A parser is one file in [`crates/kinworth-core/src/broker`](../crates/kinworth-core/src/broker). It turns the export into normalized transactions, and everything after that is shared. Please open an issue first, and use made-up data in the fixture.
