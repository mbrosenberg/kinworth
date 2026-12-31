# Export

Open the profile menu and choose **Export data**. Everyone who can sign in may download these CSV files, also a viewer:

| File | Content |
| --- | --- |
| Transactions, one file per depot | Every imported transaction in the columns of the [CSV template](import.md#depot-transactions). The file name has the depot, the institution, and the owner. |
| Holdings | Securities and crypto with account, pillar, quantity, price, value, cost, and gain, as the dashboard shows them now |
| Account balances | Every balance with the day it applies from |
| Net worth history | The stored values of the household and of each person. A row without an `owner` is the household. |
| Cash flow | Income, expenses, taxes, and savings. `payments_per_year` is `12`, `4`, or `1`, and `13` with a 13th salary. |
| Other assets | Real estate, mortgages, other assets and debts, and the yearly values of pillar 2 |
| Goals and pension | Saving goals, the pension details of each person, and the payments into pillar 3a |
| Asset classes and target | The class and the yearly costs of each security, and the target of each asset class |

The files are **not encrypted**. Keep them in a safe place, or delete them when you are done. The [audit log](audit-log.md) shows who downloaded one.

## Format

- UTF-8, commas between the columns, and a point in decimal numbers. Amounts are exact and not rounded. In the holdings, `value_currency` applies to value, cost, gains, and dividends.
- If Excel shows everything in one column, open the file with **Data → From Text/CSV**.
- Text that a spreadsheet could run as a formula gets an apostrophe in front, for example a note that begins with `=` or `-`. The same applies after a semicolon, a tab, or a line break inside a text, because some programs begin a new cell there. Numbers stay as they are. The import takes the apostrophes away again.

## Move to another ledger

- **Transactions:** create the depot, then import its file. Rows that the depot already has are skipped.
- **Net worth history:** create the people with the same names first, then import the file under **Wealth → History & monthly update**. Do this in a new ledger, because the import replaces stored values of the same day and marks them as monthly updates.
- The other files are for reading and for other programs. Nothing imports them.

The export has no users, settings, stock symbols, or ISIN replacements. To move or restore a whole ledger, use the [backup](backup.md) instead. It contains everything and stays encrypted.
