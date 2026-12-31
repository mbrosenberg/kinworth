//! Schema version 26 adds saving goals and pension details.

mod common;

use common::{dec, schema_version, temp_dir};
use kinworth_core::{
    create_account, create_family_member, create_saving_goal, delete_account, delete_family_member,
    get_pension_plan, get_saving_goal, list_family_members, list_saving_goals, open_in_memory,
    open_path, parse_month, save_pension_plan, update_saving_goal, AccountInput, Connection, Error,
    PensionPlan, SavingGoalInput, CASH_ACCOUNT_KIND,
};

const DROP_V26: &str = "
DROP TABLE saving_goals;
DROP TABLE pension_plans;
DROP TABLE pillar3a_payments;
PRAGMA user_version = 25;";

fn account(conn: &Connection, name: &str) -> String {
    create_account(
        conn,
        AccountInput {
            name: name.to_string(),
            kind: CASH_ACCOUNT_KIND.to_string(),
            category: Some("free_assets".to_string()),
            owner_id: None,
            institution: None,
        },
    )
    .unwrap()
    .label
}

fn goal(account_label: Option<&str>, owner_id: Option<i64>) -> SavingGoalInput {
    SavingGoalInput {
        name: " Journey ".to_string(),
        target_chf: dec("45000"),
        monthly_chf: dec("900.50"),
        due_month: Some(parse_month("2028-12").unwrap()),
        account_label: account_label.map(str::to_string),
        saved_chf: dec("18000"),
        owner_id,
    }
}

#[test]
fn adds_empty_planning_tables_to_a_ledger_of_schema_v25() {
    let path = temp_dir("schema-v26").join("ledger-v25.db");
    {
        let conn = open_path(&path).unwrap();
        account(&conn, "Savings");
        conn.execute_batch(DROP_V26).unwrap();
    }
    for _ in 0..2 {
        let conn = open_path(&path).unwrap();
        assert_eq!(schema_version(&conn), 26);
        assert!(list_saving_goals(&conn).unwrap().is_empty());
    }
    let conn = open_path(&path).unwrap();
    create_saving_goal(&conn, goal(Some("Savings"), None)).unwrap();
    drop(conn);
    assert_eq!(
        list_saving_goals(&open_path(&path).unwrap()).unwrap().len(),
        1
    );
}

#[test]
fn a_goal_keeps_its_amounts_and_loses_only_a_deleted_account() {
    let conn = open_in_memory().unwrap();
    let label = account(&conn, "Savings");
    let stored = create_saving_goal(&conn, goal(Some(&label), None)).unwrap();
    assert_eq!(stored.name, "Journey");
    assert_eq!(stored.monthly_chf, dec("900.50"));
    assert_eq!(stored.due_month, parse_month("2028-12").ok());
    assert_eq!(stored.account_label.as_deref(), Some(label.as_str()));

    assert!(matches!(
        create_saving_goal(&conn, goal(Some(&label), None)),
        Err(Error::GoalAccountTaken(_))
    ));
    // The goal itself may keep its account.
    update_saving_goal(&conn, stored.id, goal(Some(&label), None)).unwrap();

    delete_account(&conn, &label).unwrap();
    let kept = get_saving_goal(&conn, stored.id).unwrap();
    assert_eq!(kept.account_label, None);
    assert_eq!(kept.target_chf, dec("45000"));
}

#[test]
fn rejects_goals_that_make_no_sense() {
    let conn = open_in_memory().unwrap();
    for wrong in [
        SavingGoalInput {
            name: "  ".to_string(),
            ..goal(None, None)
        },
        SavingGoalInput {
            target_chf: dec("0"),
            ..goal(None, None)
        },
        SavingGoalInput {
            monthly_chf: dec("-1"),
            ..goal(None, None)
        },
    ] {
        assert!(matches!(
            create_saving_goal(&conn, wrong),
            Err(Error::InvalidGoal)
        ));
    }
    assert!(parse_month("2028-13").is_err());
    assert!(matches!(
        create_saving_goal(&conn, goal(Some("Nowhere"), None)),
        Err(Error::UnknownAccount(_))
    ));
}

#[test]
fn a_deleted_person_leaves_the_goals_and_takes_the_pension_details() {
    let conn = open_in_memory().unwrap();
    let person = create_family_member(&conn, "Person C").unwrap().id;
    let plan = PensionPlan {
        birth_year: Some(1988),
        ahv_monthly_chf: Some(dec("2300")),
        fund_monthly_chf: None,
        buy_in_chf: Some(dec("48000")),
        pillar3a_payments: vec![(2025, dec("5000")), (2026, dec("7258"))],
    };
    save_pension_plan(&conn, person, &plan).unwrap();
    assert_eq!(get_pension_plan(&conn, person).unwrap(), plan);

    let fewer = PensionPlan {
        pillar3a_payments: vec![(2026, dec("7258"))],
        ..plan
    };
    save_pension_plan(&conn, person, &fewer).unwrap();
    assert_eq!(get_pension_plan(&conn, person).unwrap(), fewer);

    let stored = create_saving_goal(&conn, goal(None, Some(person))).unwrap();
    delete_family_member(&conn, person).unwrap();
    let joint = joint(&conn);
    assert_eq!(get_saving_goal(&conn, stored.id).unwrap().owner_id, joint);
    assert_eq!(
        get_pension_plan(&conn, person).unwrap(),
        PensionPlan::default()
    );
}

#[test]
fn pension_details_need_a_person_and_plausible_values() {
    let conn = open_in_memory().unwrap();
    let person = create_family_member(&conn, "Person C").unwrap().id;
    let with = |payments: Vec<(i32, _)>, birth_year| PensionPlan {
        birth_year,
        pillar3a_payments: payments,
        ..PensionPlan::default()
    };
    for (member, plan) in [
        (joint(&conn), with(Vec::new(), Some(1988))),
        (person, with(Vec::new(), Some(188))),
        (person, with(vec![(2024, dec("1"))], None)),
        (person, with(vec![(2025, dec("-1"))], None)),
        (person, with(vec![(2025, dec("1")), (2025, dec("2"))], None)),
    ] {
        assert!(matches!(
            save_pension_plan(&conn, member, &plan),
            Err(Error::InvalidPensionPlan)
        ));
    }
}

fn joint(conn: &Connection) -> i64 {
    list_family_members(conn)
        .unwrap()
        .into_iter()
        .find(|member| member.kind == "joint")
        .unwrap()
        .id
}
