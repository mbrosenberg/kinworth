//! Command-line harness for the Kinworth ledger and pricing cache.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;

use clap::{Parser, Subcommand};
use kinworth_core::{
    amount_in_range, get_base_currency, import_transactions, key_file_exists, list_fx_rates,
    list_listings, list_market_prices, load_key_file, open_path, open_path_with_key,
    parse_iso_date, portfolio_summary, refresh_market_data, render_cash_report, render_summary,
    render_valuation, set_account_cash, set_manual_fx_rate, set_manual_listing, set_manual_price,
    unwrap_with_password, CachePolicy, CachingPricingService, Connection, DepotCsvParser, FxQuote,
    ImportOutcome, InstrumentListing, NoopProvider, PriceQuote, RefreshMode, StatementParser,
    UreqHttp, MANUAL_SOURCE,
};
use rust_decimal::Decimal;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::from(1)
        }
    }
}

#[derive(Parser)]
#[command(
    name = "kinworth",
    version,
    about = "Import broker CSV files, cache prices and FX rates, and value the portfolio",
    arg_required_else_help = true
)]
struct Cli {
    /// Household password for an encrypted ledger.
    ///
    /// Prefer the environment variable. Other users of the machine can see
    /// the arguments of a running command.
    #[arg(long, global = true, env = "KINWORTH_PASSWORD", hide_env_values = true)]
    password: Option<String>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Import account-tagged CSV files, then print counts and CHF totals.
    Import {
        /// SQLite database path. Created if it does not exist.
        #[arg(long)]
        db: PathBuf,
        /// Account label. Repeat once per --csv, in the same order.
        #[arg(long = "account", required = true)]
        accounts: Vec<String>,
        /// Depot CSV path. Repeat once per --account, in the same order.
        #[arg(long = "csv", required = true)]
        csvs: Vec<PathBuf>,
    },
    /// Print transaction counts, CHF totals, and manual cash balances.
    Summary {
        /// Existing SQLite database path.
        #[arg(long)]
        db: PathBuf,
    },
    /// Set one manual cash balance for an existing account.
    ///
    /// Omit --currency to store CHF, which matches older commands.
    SetCash {
        /// Existing SQLite database path.
        #[arg(long)]
        db: PathBuf,
        /// Account label, such as the label used at import time.
        #[arg(long)]
        account: String,
        /// Cash amount in --currency, as an exact decimal such as 100.00. Zero removes that currency.
        #[arg(long)]
        amount: String,
        /// ISO 4217 currency code. Defaults to CHF.
        #[arg(long, default_value = "CHF")]
        currency: String,
    },
    /// Cache a manual security price.
    SetPrice {
        /// SQLite database path. Created if it does not exist.
        #[arg(long)]
        db: PathBuf,
        /// 12-character ISIN.
        #[arg(long)]
        isin: String,
        /// Price date, YYYY-MM-DD.
        #[arg(long)]
        date: String,
        /// Positive price in --currency, as an exact decimal.
        #[arg(long)]
        price: String,
        /// ISO 4217 currency code, such as CHF, USD, or EUR.
        #[arg(long)]
        currency: String,
        /// Provider id. Defaults to "manual".
        #[arg(long, default_value = MANUAL_SOURCE)]
        source: String,
    },
    /// List cached security prices.
    ListPrices {
        /// Existing SQLite database path.
        #[arg(long)]
        db: PathBuf,
        /// Limit the list to one ISIN.
        #[arg(long)]
        isin: Option<String>,
    },
    /// Cache a manual FX rate. The rate is quote currency per 1 base currency.
    SetFx {
        /// SQLite database path. Created if it does not exist.
        #[arg(long)]
        db: PathBuf,
        /// Currency being converted from, such as USD.
        #[arg(long)]
        base: String,
        /// Currency being converted to, such as CHF.
        #[arg(long)]
        quote: String,
        /// Rate date, YYYY-MM-DD.
        #[arg(long)]
        date: String,
        /// Positive quote-currency amount for 1 base-currency unit.
        #[arg(long)]
        rate: String,
        /// Provider id. Defaults to "manual".
        #[arg(long, default_value = MANUAL_SOURCE)]
        source: String,
    },
    /// List cached FX rates.
    ListFx {
        /// Existing SQLite database path.
        #[arg(long)]
        db: PathBuf,
    },
    /// Fetch free daily prices and FX rates into the cache.
    ///
    /// Uses Frankfurter/ECB for FX, OpenFIGI for listings, and Yahoo Finance
    /// for daily closes. When Yahoo has no quote, free fallback providers are
    /// tried. A failed fetch keeps the previous cache. This command never
    /// starts a background timer.
    Refresh {
        /// Existing SQLite database path.
        #[arg(long)]
        db: PathBuf,
    },
    /// Store a user listing override for one ISIN.
    SetListing {
        /// SQLite database path. Created if it does not exist.
        #[arg(long)]
        db: PathBuf,
        /// 12-character ISIN.
        #[arg(long)]
        isin: String,
        /// Exchange code, such as SW or GY.
        #[arg(long)]
        exchange: String,
        /// Trading symbol on that exchange.
        #[arg(long)]
        symbol: String,
        /// Quote currency of the listing.
        #[arg(long)]
        currency: String,
    },
    /// List stored ISIN listings.
    ListListings {
        /// Existing SQLite database path.
        #[arg(long)]
        db: PathBuf,
    },
    /// Value positions and manual cash in CHF.
    ///
    /// Uses cached prices and FX rates only. Missing quotes are reported and
    /// are not replaced with a guessed price.
    Value {
        /// Existing SQLite database path.
        #[arg(long)]
        db: PathBuf,
        /// Use the latest cached quote on or before this YYYY-MM-DD date.
        #[arg(long)]
        as_of: Option<String>,
    },
}

fn open_ledger(
    db: &Path,
    password: Option<&str>,
) -> Result<Connection, Box<dyn std::error::Error>> {
    if key_file_exists(db) {
        let password = password.ok_or("encrypted ledger requires --password")?;
        let key_file = load_key_file(db)?;
        let master = unwrap_with_password(&key_file, password)?;
        Ok(open_path_with_key(db, &master)?)
    } else {
        Ok(open_path(db)?)
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let password = cli.password.as_deref();
    match cli.command {
        Command::Import { db, accounts, csvs } => import_files(&db, &accounts, &csvs, password),
        Command::Summary { db } => {
            require_db(&db)?;
            let conn = open_ledger(&db, password)?;
            print!("{}", render_summary(&portfolio_summary(&conn)?));
            print!("{}", render_cash_report(&value_book(&conn)?));
            Ok(())
        }
        Command::SetCash {
            db,
            account,
            amount,
            currency,
        } => set_account_cash_cmd(&db, &account, &amount, &currency, password),
        Command::SetPrice {
            db,
            isin,
            date,
            price,
            currency,
            source,
        } => {
            let conn = open_ledger(&db, password)?;
            let quote = set_manual_price(
                &conn,
                &isin,
                &date,
                parse_decimal("price", &price)?,
                &currency,
                Some(&source),
            )?;
            print_price(&quote);
            Ok(())
        }
        Command::ListPrices { db, isin } => {
            require_db(&db)?;
            let conn = open_ledger(&db, password)?;
            print_prices(&list_market_prices(&conn, isin.as_deref())?);
            Ok(())
        }
        Command::SetFx {
            db,
            base,
            quote,
            date,
            rate,
            source,
        } => {
            let conn = open_ledger(&db, password)?;
            let stored = set_manual_fx_rate(
                &conn,
                &base,
                &quote,
                &date,
                parse_decimal("FX rate", &rate)?,
                Some(&source),
            )?;
            print_fx(&stored);
            Ok(())
        }
        Command::ListFx { db } => {
            require_db(&db)?;
            let conn = open_ledger(&db, password)?;
            print_fx_rates(&list_fx_rates(&conn)?);
            Ok(())
        }
        Command::Refresh { db } => {
            require_db(&db)?;
            let conn = open_ledger(&db, password)?;
            let report = refresh_market_data(&conn, &UreqHttp::new(), RefreshMode::Explicit)?;
            println!("Listings resolved: {}", report.listings_resolved);
            println!("Prices updated: {}", report.prices_updated);
            println!("Prices skipped: {}", report.prices_skipped);
            println!("Prices failed: {}", report.prices_failed);
            println!("Crypto updated: {}", report.crypto_updated);
            println!("Crypto skipped: {}", report.crypto_skipped);
            println!("Crypto failed: {}", report.crypto_failed);
            println!("FX updated: {}", report.fx_updated);
            println!("FX failed: {}", report.fx_failed);
            println!("FX ok: {}", report.fx_ok);
            if let Some(error) = &report.fx_error {
                println!("FX error: {error}");
            }
            for failure in &report.failed_prices {
                println!("Price failed: {} ({})", failure.instrument, failure.reason);
            }
            for failure in &report.failed_crypto {
                println!("Crypto failed: {} ({})", failure.instrument, failure.reason);
            }
            match report.prices_as_of {
                Some(date) => println!("Prices as of: {date}"),
                None => println!("Prices as of: none"),
            }
            match report.fx_as_of {
                Some(date) => println!("FX as of: {date}"),
                None => println!("FX as of: none"),
            }
            Ok(())
        }
        Command::SetListing {
            db,
            isin,
            exchange,
            symbol,
            currency,
        } => {
            let conn = open_ledger(&db, password)?;
            let listing = set_manual_listing(&conn, &isin, &exchange, &symbol, &currency)?;
            print_listing(&listing);
            Ok(())
        }
        Command::ListListings { db } => {
            require_db(&db)?;
            let conn = open_ledger(&db, password)?;
            print_listings(&list_listings(&conn)?);
            Ok(())
        }
        Command::Value { db, as_of } => {
            require_db(&db)?;
            let as_of = as_of.as_deref().map(parse_iso_date).transpose()?;
            let conn = open_ledger(&db, password)?;
            let base = get_base_currency(&conn)?;
            let engine = CachingPricingService::new(NoopProvider, NoopProvider);
            let valuation = engine.value_portfolio(&conn, as_of, &CachePolicy::default())?;
            print!("{}", render_valuation(&valuation));
            if valuation.portfolio_total.is_none()
                || valuation.unrealized_pnl.is_none()
                || valuation.unpriced_position_count > 0
            {
                eprintln!("warning: valuation is incomplete in {base}");
            }
            Ok(())
        }
    }
}

fn require_db(db: &Path) -> Result<(), Box<dyn std::error::Error>> {
    if db.exists() {
        Ok(())
    } else {
        Err(format!("database not found: {}", db.display()).into())
    }
}

fn parse_decimal(label: &str, raw: &str) -> Result<Decimal, Box<dyn std::error::Error>> {
    Decimal::from_str(raw.trim())
        .ok()
        .filter(|value| amount_in_range(*value))
        .ok_or_else(|| format!("invalid {label} '{raw}'").into())
}

fn set_account_cash_cmd(
    db: &Path,
    account: &str,
    amount: &str,
    currency: &str,
    password: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    require_db(db)?;
    let amount = parse_decimal("cash amount", amount)?;
    let conn = open_ledger(db, password)?;
    let balance = set_account_cash(&conn, account, currency, amount)?;
    println!("Account: {}", balance.account_label);
    println!("Currency: {}", balance.currency);
    println!("Amount: {}", balance.amount);
    println!("Updated at: {}", balance.updated_at);
    print!("{}", render_cash_report(&value_book(&conn)?));
    Ok(())
}

fn value_book(
    conn: &kinworth_core::Connection,
) -> kinworth_core::Result<kinworth_core::PortfolioValuation> {
    let engine = CachingPricingService::new(NoopProvider, NoopProvider);
    engine.value_portfolio(conn, None, &CachePolicy::default())
}

fn print_price(quote: &PriceQuote) {
    println!("ISIN: {}", quote.isin);
    println!("As of: {}", quote.as_of_date);
    println!("Price: {} {}", quote.price, quote.currency);
    println!("Source: {}", quote.source);
    println!(
        "Fetched at: {}",
        quote.fetched_at.format("%Y-%m-%dT%H:%M:%SZ")
    );
}

fn print_prices(quotes: &[PriceQuote]) {
    if quotes.is_empty() {
        println!("No cached prices.");
        return;
    }
    for quote in quotes {
        println!(
            "{}  {}  {} {}  {}  {}",
            quote.isin,
            quote.as_of_date,
            quote.price,
            quote.currency,
            quote.source,
            quote.fetched_at.format("%Y-%m-%dT%H:%M:%SZ")
        );
    }
}

fn print_fx(quote: &FxQuote) {
    println!("Pair: {}/{}", quote.base_currency, quote.quote_currency);
    println!("As of: {}", quote.as_of_date);
    println!("Rate: {}", quote.rate);
    println!("Source: {}", quote.source);
    println!(
        "Fetched at: {}",
        quote.fetched_at.format("%Y-%m-%dT%H:%M:%SZ")
    );
}

fn print_listing(listing: &InstrumentListing) {
    println!("ISIN: {}", listing.isin);
    println!("Exchange: {}", listing.exchange);
    println!("Symbol: {}", listing.symbol);
    println!("Currency: {}", listing.currency);
    println!("Source: {}", listing.source);
}

fn print_listings(listings: &[InstrumentListing]) {
    if listings.is_empty() {
        println!("No stored listings.");
        return;
    }
    for listing in listings {
        println!(
            "{}  {}  {}  {}  {}",
            listing.isin, listing.exchange, listing.symbol, listing.currency, listing.source
        );
    }
}

fn print_fx_rates(quotes: &[FxQuote]) {
    if quotes.is_empty() {
        println!("No cached FX rates.");
        return;
    }
    for quote in quotes {
        println!(
            "{}/{}  {}  {}  {}  {}",
            quote.base_currency,
            quote.quote_currency,
            quote.as_of_date,
            quote.rate,
            quote.source,
            quote.fetched_at.format("%Y-%m-%dT%H:%M:%SZ")
        );
    }
}

fn import_files(
    db: &Path,
    accounts: &[String],
    csvs: &[PathBuf],
    password: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    if accounts.len() != csvs.len() {
        return Err("each --account flag needs one --csv flag in the same order".into());
    }
    if accounts.iter().any(|label| label.trim().is_empty()) {
        return Err("account label must not be empty".into());
    }

    let parser = DepotCsvParser;
    let mut parsed = Vec::with_capacity(accounts.len());
    for (account, path) in accounts.iter().zip(csvs) {
        let bytes = std::fs::read(path)
            .map_err(|err| format!("failed to read {}: {err}", path.display()))?;
        let statement = DepotCsvParser::parse_statement_csv(&bytes)?;
        let source_name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        parsed.push((account.clone(), source_name, statement));
    }

    let mut conn = open_ledger(db, password)?;
    let mut outcomes = Vec::with_capacity(parsed.len());
    for (account, source_name, statement) in parsed {
        let mut outcome = import_transactions(
            &mut conn,
            &parser,
            &account,
            source_name.as_deref(),
            &statement.transactions,
        )?;
        outcome.skipped_rows = statement.skipped;
        outcomes.push(outcome);
    }

    println!("Database: {}", db.display());
    println!("Broker: {}", parser.profile().name);
    println!();
    for outcome in &outcomes {
        print!("{}", render_import(outcome));
        println!();
    }
    print!("{}", render_summary(&portfolio_summary(&conn)?));
    print!("{}", render_cash_report(&value_book(&conn)?));
    Ok(())
}

fn render_import(outcome: &ImportOutcome) -> String {
    let source = outcome.source_name.as_deref().unwrap_or("(none)");
    let mut text = format!(
        "Imported {label}\n  source: {source}\n  parsed: {parsed}\n  inserted: {inserted}\n  duplicates skipped: {skipped}\n",
        label = outcome.account_label,
        parsed = outcome.parsed,
        inserted = outcome.inserted,
        skipped = outcome.duplicates_skipped,
    );
    if !outcome.skipped_rows.is_empty() {
        text.push_str(&format!(
            "  unsupported rows skipped: {}\n",
            outcome.skipped_rows.len()
        ));
        for row in &outcome.skipped_rows {
            text.push_str(&format!("    line {}: {}\n", row.line, row.reason));
        }
    }
    text
}
