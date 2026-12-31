//! Schema version 27 adds asset classes, fund costs, and the target allocation.

mod common;

use common::{dec, schema_version, temp_dir};
use kinworth_core::{
    list_allocation_targets, list_security_profiles, open_in_memory, open_path,
    save_allocation_targets, save_security_profile, upsert_isin_alias, AssetClass, Connection,
    Error,
};

const DROP_V27: &str = "
DROP TABLE security_profiles;
DROP TABLE allocation_targets;
PRAGMA user_version = 26;";

const WORLD: &str = "IE00SYNTH001";
const SWISS: &str = "CH00SYNTH001";

fn add_securities(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO securities (isin, name, as_of) VALUES
            ('IE00SYNTH001', 'Sample World ETF', '2024-01-01'),
            ('CH00SYNTH001', 'Sample Industries', '2024-01-01');",
    )
    .unwrap();
}

#[test]
fn adds_empty_analysis_tables_to_a_ledger_of_schema_v26() {
    let path = temp_dir("schema-v27").join("ledger-v26.db");
    {
        let conn = open_path(&path).unwrap();
        add_securities(&conn);
        conn.execute_batch(DROP_V27).unwrap();
    }
    for _ in 0..2 {
        let conn = open_path(&path).unwrap();
        assert_eq!(schema_version(&conn), 27);
        assert!(list_allocation_targets(&conn).unwrap().is_empty());
    }
    let conn = open_path(&path).unwrap();
    save_security_profile(&conn, WORLD, None, Some(dec("0.2"))).unwrap();
    drop(conn);
    let profiles = list_security_profiles(&open_path(&path).unwrap()).unwrap();
    assert_eq!(profiles[1].ter_pct, Some(dec("0.2")));
}

#[test]
fn a_security_has_a_guessed_class_until_one_is_set() {
    let conn = open_in_memory().unwrap();
    add_securities(&conn);
    let profile = |isin: &str| {
        list_security_profiles(&conn)
            .unwrap()
            .into_iter()
            .find(|profile| profile.isin == isin)
            .unwrap()
    };
    assert_eq!(profile(WORLD).asset_class, AssetClass::StocksWorld);
    assert_eq!(profile(SWISS).asset_class, AssetClass::StocksSwiss);
    assert!(profile(SWISS).guessed);
    assert_eq!(profile(SWISS).ter_pct, None);

    save_security_profile(&conn, SWISS, Some(AssetClass::Mixed), Some(dec("0.40"))).unwrap();
    let saved = profile(SWISS);
    assert_eq!(saved.asset_class, AssetClass::Mixed);
    assert!(!saved.guessed);
    assert_eq!(saved.ter_pct, Some(dec("0.4")));

    save_security_profile(&conn, SWISS, None, None).unwrap();
    assert!(profile(SWISS).guessed);
    assert_eq!(profile(SWISS).ter_pct, None);

    assert!(matches!(
        save_security_profile(&conn, "IE00SYNTH009", None, None),
        Err(Error::UnknownSecurity(_))
    ));
    for ter in ["-0.1", "10.01"] {
        assert!(matches!(
            save_security_profile(&conn, WORLD, None, Some(dec(ter))),
            Err(Error::InvalidSecurityProfile)
        ));
    }
}

#[test]
fn a_replaced_isin_is_not_listed() {
    let conn = open_in_memory().unwrap();
    add_securities(&conn);
    upsert_isin_alias(&conn, SWISS, WORLD, None).unwrap();
    let profiles = list_security_profiles(&conn).unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].isin, WORLD);
}

#[test]
fn guesses_the_class_from_the_name() {
    for (isin, name, class) in [
        (
            "IE00SYNTH001",
            "Sample Global Aggregate Bond ETF",
            AssetClass::Bonds,
        ),
        (
            "CH00SYNTH001",
            "Sample Obligationen Fonds",
            AssetClass::Bonds,
        ),
        ("CH00SYNTH001", "Sample SPI ETF", AssetClass::StocksSwiss),
        (
            "CH00SYNTH001",
            "Sample World Index Fund",
            AssetClass::StocksWorld,
        ),
        (
            "CH00SYNTH001",
            "Sample Swiss Real Estate Fund",
            AssetClass::RealEstate,
        ),
        ("CH00SYNTH001", "Sample Gold ETF", AssetClass::Commodities),
        ("CH00SYNTH001", "Sample Strategy 75", AssetClass::Mixed),
        ("CH00SYNTH001", "Sample Bitcoin ETP", AssetClass::Crypto),
        ("US00SYNTH001", "Sample Corp", AssetClass::StocksWorld),
    ] {
        assert_eq!(AssetClass::guess(isin, name), class, "{name}");
    }
}

#[test]
fn targets_add_up_to_all_or_nothing() {
    let conn = open_in_memory().unwrap();
    let targets = [
        (AssetClass::Bonds, dec("20")),
        (AssetClass::StocksWorld, dec("80")),
        (AssetClass::Crypto, dec("0")),
    ];
    save_allocation_targets(&conn, &targets).unwrap();
    let stored = [
        (AssetClass::StocksWorld, dec("80")),
        (AssetClass::Bonds, dec("20")),
    ];
    assert_eq!(list_allocation_targets(&conn).unwrap(), stored);

    for wrong in [
        vec![(AssetClass::Bonds, dec("99"))],
        vec![
            (AssetClass::Bonds, dec("120")),
            (AssetClass::Mixed, dec("-20")),
        ],
        vec![
            (AssetClass::Bonds, dec("50")),
            (AssetClass::Bonds, dec("50")),
        ],
    ] {
        assert!(matches!(
            save_allocation_targets(&conn, &wrong),
            Err(Error::InvalidAllocationTargets)
        ));
        assert_eq!(list_allocation_targets(&conn).unwrap(), stored);
    }

    save_allocation_targets(&conn, &[]).unwrap();
    assert!(list_allocation_targets(&conn).unwrap().is_empty());
}
