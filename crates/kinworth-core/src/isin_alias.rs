//! Successor ISINs for fund mergers and identifier migrations.
//!
//! Brokers sometimes keep historical fills on an old ISIN and later fills on a
//! successor ISIN without writing a transfer. An alias maps the old identifier
//! onto the canonical successor so positions, prices, and valuation stay whole.

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{params, Connection, OptionalExtension};

use crate::currency::normalize_isin;
use crate::db_util::{table_exists, timestamp};
use crate::error::{Error, Result};

const ALIAS_SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS isin_aliases (
    from_isin TEXT PRIMARY KEY,
    to_isin TEXT NOT NULL,
    note TEXT,
    created_at TEXT NOT NULL
);
";

const MAX_NOTE_CHARS: usize = 240;

/// One stored mapping from a retired ISIN onto its successor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsinAlias {
    pub from_isin: String,
    pub to_isin: String,
    pub note: Option<String>,
    pub created_at: String,
}

/// Create the alias table used by schema version 10.
pub fn ensure_alias_table(conn: &Connection) -> Result<()> {
    conn.execute_batch(ALIAS_SCHEMA)?;
    Ok(())
}

/// Aliases ordered by retired ISIN.
pub fn list_isin_aliases(conn: &Connection) -> Result<Vec<IsinAlias>> {
    if !table_exists(conn, "isin_aliases")? {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT from_isin, to_isin, note, created_at
         FROM isin_aliases
         ORDER BY from_isin",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(IsinAlias {
            from_isin: row.get(0)?,
            to_isin: row.get(1)?,
            note: row.get(2)?,
            created_at: row.get(3)?,
        })
    })?;
    let mut aliases = Vec::new();
    for row in rows {
        aliases.push(row?);
    }
    Ok(aliases)
}

/// Direct `from_isin -> to_isin` map. Callers resolve chains with [`resolve_isin`].
pub fn alias_map(conn: &Connection) -> Result<BTreeMap<String, String>> {
    Ok(list_isin_aliases(conn)?
        .into_iter()
        .map(|alias| (alias.from_isin, alias.to_isin))
        .collect())
}

/// Retired ISINs that must not be priced on their own.
pub fn aliased_from_isins(conn: &Connection) -> Result<BTreeSet<String>> {
    Ok(list_isin_aliases(conn)?
        .into_iter()
        .map(|alias| alias.from_isin)
        .collect())
}

/// Follow alias chains to the canonical successor.
///
/// `A -> B -> C` resolves to `C`. A missing alias returns the normalized ISIN.
pub fn resolve_isin(isin: &str, aliases: &BTreeMap<String, String>) -> Result<String> {
    let start = normalize_isin(isin)?;
    let mut current = start.clone();
    let mut seen = BTreeSet::new();
    while let Some(next) = aliases.get(&current) {
        if !seen.insert(current.clone()) {
            return Err(Error::IsinAliasCycle {
                from_isin: start,
                to_isin: next.clone(),
            });
        }
        current = next.clone();
        if seen.len() > aliases.len() {
            return Err(Error::IsinAliasCycle {
                from_isin: start,
                to_isin: current,
            });
        }
    }
    Ok(current)
}

/// Resolve `isin` with the aliases stored in `conn`.
pub fn canonical_isin(conn: &Connection, isin: &str) -> Result<String> {
    resolve_isin(isin, &alias_map(conn)?)
}

/// Store or replace one alias, then rebuild derived positions.
pub fn upsert_isin_alias(
    conn: &Connection,
    from_isin: &str,
    to_isin: &str,
    note: Option<&str>,
) -> Result<IsinAlias> {
    ensure_alias_table(conn)?;
    let from_isin = normalize_isin(from_isin)?;
    let to_isin = normalize_isin(to_isin)?;
    if from_isin == to_isin {
        return Err(Error::InvalidIsinAlias(
            "from_isin and to_isin must be different".to_string(),
        ));
    }
    let note = normalize_note(note)?;
    let mut aliases = alias_map(conn)?;
    aliases.insert(from_isin.clone(), to_isin.clone());
    reject_cycles(&aliases)?;
    let created_at = timestamp();
    conn.execute(
        "INSERT INTO isin_aliases (from_isin, to_isin, note, created_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(from_isin) DO UPDATE SET
            to_isin = excluded.to_isin,
            note = excluded.note",
        params![from_isin, to_isin, note, created_at],
    )?;
    copy_listing_if_missing(conn, &from_isin, &to_isin)?;
    crate::storage::rebuild_all_positions(conn)?;
    load_alias(conn, &from_isin)
}

/// Remove one alias and rebuild derived positions.
pub fn delete_isin_alias(conn: &Connection, from_isin: &str) -> Result<()> {
    ensure_alias_table(conn)?;
    let from_isin = normalize_isin(from_isin)?;
    let changed = conn.execute(
        "DELETE FROM isin_aliases WHERE from_isin = ?1",
        params![from_isin],
    )?;
    if changed == 0 {
        return Err(Error::UnknownIsinAlias(from_isin));
    }
    crate::storage::rebuild_all_positions(conn)?;
    Ok(())
}

fn load_alias(conn: &Connection, from_isin: &str) -> Result<IsinAlias> {
    conn.query_row(
        "SELECT from_isin, to_isin, note, created_at
         FROM isin_aliases
         WHERE from_isin = ?1",
        params![from_isin],
        |row| {
            Ok(IsinAlias {
                from_isin: row.get(0)?,
                to_isin: row.get(1)?,
                note: row.get(2)?,
                created_at: row.get(3)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| Error::UnknownIsinAlias(from_isin.to_string()))
}

fn reject_cycles(aliases: &BTreeMap<String, String>) -> Result<()> {
    for from_isin in aliases.keys() {
        resolve_isin(from_isin, aliases)?;
    }
    Ok(())
}

fn copy_listing_if_missing(conn: &Connection, from_isin: &str, to_isin: &str) -> Result<()> {
    if crate::listings::get_listing(conn, to_isin)?.is_some() {
        return Ok(());
    }
    let Some(listing) = crate::listings::get_listing(conn, from_isin)? else {
        return Ok(());
    };
    crate::listings::upsert_listing(
        conn,
        to_isin,
        &listing.exchange,
        &listing.symbol,
        &listing.currency,
        &listing.source,
    )?;
    Ok(())
}

fn normalize_note(note: Option<&str>) -> Result<Option<String>> {
    let Some(note) = note.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    if note.chars().count() > MAX_NOTE_CHARS || note.chars().any(|ch| ch.is_control()) {
        return Err(Error::InvalidIsinAlias(
            "note must be 1 to 240 characters without control characters".to_string(),
        ));
    }
    Ok(Some(note.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_in_memory;

    #[test]
    fn resolves_chains_and_rejects_cycles() {
        let conn = open_in_memory().unwrap();
        upsert_isin_alias(&conn, " ie00synth001 ", "IE00SYNTH002", Some("merger")).unwrap();
        upsert_isin_alias(&conn, "IE00SYNTH002", "IE00SYNTH003", None).unwrap();
        let aliases = alias_map(&conn).unwrap();
        assert_eq!(
            resolve_isin("IE00SYNTH001", &aliases).unwrap(),
            "IE00SYNTH003"
        );
        assert_eq!(
            list_isin_aliases(&conn).unwrap()[0].from_isin,
            "IE00SYNTH001"
        );
        let cycle = upsert_isin_alias(&conn, "IE00SYNTH003", "IE00SYNTH001", None).unwrap_err();
        assert!(matches!(cycle, Error::IsinAliasCycle { .. }));
        let same = upsert_isin_alias(&conn, "IE00SYNTH001", "IE00SYNTH001", None).unwrap_err();
        assert!(matches!(same, Error::InvalidIsinAlias(_)));
        delete_isin_alias(&conn, "IE00SYNTH001").unwrap();
        assert_eq!(list_isin_aliases(&conn).unwrap().len(), 1);
    }
}
