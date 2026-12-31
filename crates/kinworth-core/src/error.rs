use thiserror::Error;

/// Recoverable import, parse, and storage failures.
#[derive(Debug, Error)]
pub enum Error {
    #[error("CSV parse error: {0}")]
    Csv(String),

    #[error("line {line}: {message}")]
    Row { line: u64, message: String },

    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("invalid stored value: {0}")]
    Data(String),

    #[error("account label must not be empty")]
    EmptyAccount,

    #[error("account '{0}' was not found")]
    UnknownAccount(String),

    #[error("account name must be 1 to 64 characters")]
    InvalidAccountName,

    #[error("account '{0}' already exists")]
    DuplicateAccount(String),

    #[error("account '{0}' is a built-in broker account")]
    ProtectedAccount(String),

    #[error("institution {0} was not found")]
    UnknownInstitution(i64),

    #[error("institution name must be 1 to 64 characters")]
    InvalidInstitutionName,

    #[error("institution '{0}' already exists")]
    DuplicateInstitution(String),

    #[error("account category '{0}' is not supported")]
    InvalidAccountCategory(String),

    #[error("crypto symbol '{0}' must be 2 to 12 letters or digits")]
    InvalidCryptoSymbol(String),

    #[error("crypto holding {0} was not found")]
    UnknownCrypto(i64),

    #[error("quantity must be greater than zero")]
    InvalidQuantity,

    #[error("a crypto holding for {symbol} already exists in wallet '{wallet}'")]
    DuplicateCrypto { wallet: String, symbol: String },

    #[error("security '{0}' was not found")]
    UnknownSecurity(String),

    #[error("price must be greater than zero")]
    InvalidPrice,

    #[error("price source must not be empty")]
    EmptyPriceSource,

    #[error("account '{label}' already belongs to broker '{existing}', not '{incoming}'")]
    BrokerMismatch {
        label: String,
        existing: String,
        incoming: String,
    },

    #[error("unsupported database schema version {0}")]
    UnsupportedSchema(i64),

    #[error("currency code '{0}' must be three letters")]
    InvalidCurrency(String),

    #[error("ISIN '{0}' must be 12 letters or digits")]
    InvalidIsin(String),

    #[error("invalid ISIN alias: {0}")]
    InvalidIsinAlias(String),

    #[error("ISIN alias {from_isin} -> {to_isin} would create a cycle")]
    IsinAliasCycle { from_isin: String, to_isin: String },

    #[error("ISIN alias '{0}' was not found")]
    UnknownIsinAlias(String),

    #[error("date '{0}' must use YYYY-MM-DD")]
    InvalidDate(String),

    #[error("a balance cannot start on {0}: use a day from 1970 up to today")]
    InvalidBalanceDate(String),

    #[error("no balance is stored for {0}")]
    UnknownCashEntry(String),

    #[error("source must be 1 to 64 characters without control characters")]
    InvalidSource,

    #[error("FX rate must be positive")]
    InvalidFxRate,

    #[error("no price is available for {isin}")]
    MissingPrice { isin: String },

    #[error("no FX rate is available from {base_currency} to {quote_currency}")]
    MissingFx {
        base_currency: String,
        quote_currency: String,
    },

    #[error("portfolio valuation is incomplete")]
    IncompleteValuation,

    #[error("family member {0} was not found")]
    UnknownMember(i64),

    #[error("family member name must be 1 to 64 characters")]
    InvalidMemberName,

    #[error("family member '{0}' already exists")]
    DuplicateMember(String),

    #[error("family member '{0}' cannot be deleted")]
    ProtectedMember(String),

    #[error("manual item {0} was not found")]
    UnknownManual(i64),

    #[error("manual item name must be 1 to 64 characters")]
    InvalidManualName,

    #[error("manual item category '{0}' is not supported")]
    InvalidManualCategory(String),

    #[error("saving goal {0} was not found")]
    UnknownGoal(i64),

    #[error("a saving goal needs a name of 1 to 64 characters, a target above zero, and no negative amount")]
    InvalidGoal,

    #[error("account '{0}' already belongs to another saving goal")]
    GoalAccountTaken(String),

    #[error("a security takes a known asset class and yearly costs of 0 to 10 percent")]
    InvalidSecurityProfile,

    #[error("targets name each asset class once and add up to 100 percent")]
    InvalidAllocationTargets,

    #[error("pension details need a person, a plausible birth year, and no negative amount")]
    InvalidPensionPlan,

    #[error("income can be stored only for a person, not the joint owner")]
    JointIncome,

    #[error("salary months must be 12 or 13, not {0}")]
    InvalidSalaryMonths(i64),

    #[error("recurring expense {0} was not found")]
    UnknownExpense(i64),

    #[error("expense name must be 1 to 64 characters")]
    InvalidExpenseName,

    #[error("expense category '{0}' is not supported")]
    InvalidExpenseCategory(String),

    #[error("expense frequency '{0}' is not supported")]
    InvalidExpenseFrequency(String),

    #[error("cash-flow category '{0}' was not found")]
    UnknownCashflowCategory(String),

    #[error("cash-flow category '{0}' is built-in")]
    ProtectedCashflowCategory(String),

    #[error("cash-flow category '{0}' is not supported")]
    InvalidCashflowCategory(String),

    #[error("cash-flow category color '{0}' must be a hex value")]
    InvalidCashflowColor(String),

    #[error("recurring saving {0} was not found")]
    UnknownSaving(i64),

    #[error("saving category '{0}' is not supported")]
    InvalidSavingCategory(String),

    #[error("saving splits must use people and add up to the allocation amount")]
    InvalidSavingSplit,

    #[error("a savings allocation must belong to a person")]
    InvalidSavingOwner,

    #[error("recurring tax {0} was not found")]
    UnknownTax(i64),

    #[error("tax category '{0}' is not supported")]
    InvalidTaxCategory(String),

    #[error("tax splits must use people and add up to the tax amount")]
    InvalidTaxSplit,

    #[error("a tax allocation must belong to a person or the joint owner")]
    InvalidTaxOwner,

    #[error("{provider} market data provider failed: {message}")]
    Provider {
        provider: &'static str,
        message: String,
    },

    #[error("position kind '{0}' is not supported")]
    UnknownPositionKind(String),

    #[error("time zone '{0}' is not a known IANA time zone")]
    InvalidTimezone(String),

    #[error("projection horizon {0} must be an integer from 1 to 20 years")]
    InvalidProjectionHorizon(i64),

    #[error("Pillar 2 year {0} must be between 1970 and 2100")]
    InvalidPillar2Year(i32),

    #[error("Pillar 2 value must be a decimal greater than or equal to zero")]
    InvalidPillar2Value,

    #[error("Pillar 2 entry for year {year} was not found")]
    UnknownPillar2Entry { year: i32 },

    #[error("account '{0}' does not take yearly Pillar 2 values")]
    Pillar2AccountRequired(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("password must be at least 10 characters")]
    PasswordTooShort,

    #[error("invalid password")]
    InvalidPassword,

    #[error("invalid recovery key")]
    InvalidRecoveryKey,

    #[error("database encryption failed: {0}")]
    Encryption(String),

    #[error("user '{0}' was not found")]
    UnknownUser(String),

    #[error("username '{0}' already exists")]
    DuplicateUsername(String),

    #[error("OIDC subject '{0}' already exists")]
    DuplicateOidcSubject(String),

    #[error("{0}")]
    InvalidUser(String),

    #[error("the last active admin cannot be removed or demoted")]
    LastAdmin,

    #[error("{0}")]
    InvalidSettings(String),
}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn row_error(line: u64, message: impl Into<String>) -> Error {
    Error::Row {
        line,
        message: message.into(),
    }
}
