//! The check of open SSO sessions with the provider.

use std::time::{Duration, Instant};

use kinworth_server::{
    check_sso_sessions, SSO_CHECK_INTERVAL, SSO_UNCHECKED_TTL, SSO_UNCONFIRMED_TTL,
};

use super::*;

/// A provider that hands out refresh tokens, and a server that maps its groups.
async fn checked_provider(groups: &[&str]) -> (MockIdp, tempfile::TempDir, AppState) {
    let groups = groups.iter().map(ToString::to_string).collect();
    let (issuer, idp) =
        start_mock_idp_with_groups("checked-subject", "checked@example.com", true, groups).await;
    idp.refresh.lock().unwrap().enabled = true;
    let (dir, state) =
        setup_state_with_oidc(Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP)));
    setup_unlock_and_logout(&state).await;
    (idp, dir, state)
}

async fn sso_login(state: &AppState) -> String {
    let finish = complete_oidc_login(state).await;
    assert_eq!(finish.location(), "/");
    session_cookie(&finish)
}

/// Check every session that is due after `elapsed`.
async fn check_after(state: &AppState, elapsed: Duration) {
    let state = state.clone();
    tokio::task::spawn_blocking(move || check_sso_sessions(&state, Instant::now() + elapsed))
        .await
        .unwrap()
        .unwrap();
}

/// The household password of a user with both ways to sign in keeps working.
async fn admin_with_both(state: &AppState) -> String {
    link_admin_to_email(state, "checked@example.com").await
}

#[tokio::test]
async fn a_removed_group_ends_the_sso_session_but_no_password_session() {
    let (idp, _dir, state) = checked_provider(&[ADMIN_GROUP]).await;
    let password = admin_with_both(&state).await;
    let sso = sso_login(&state).await;
    idp.groups.lock().unwrap().clear();

    check_after(&state, SSO_CHECK_INTERVAL / 2).await;
    assert_eq!(session_role(&state, &sso).await, "admin");
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "");
    assert_eq!(session_role(&state, &password).await, "admin");
}

#[tokio::test]
async fn a_check_changes_the_role_and_uses_the_rotated_token_next() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    let sso = sso_login(&state).await;
    assert_eq!(session_role(&state, &sso).await, "member");
    *idp.groups.lock().unwrap() = vec![ADMIN_GROUP.to_string()];
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "admin");

    // The mock no longer accepts the token that the first check has used.
    *idp.groups.lock().unwrap() = vec![MEMBER_GROUP.to_string()];
    check_after(&state, SSO_CHECK_INTERVAL * 2).await;
    assert_eq!(session_role(&state, &sso).await, "member");
    assert_eq!(idp.refresh.lock().unwrap().issued, 3);
}

#[tokio::test]
async fn a_changed_role_and_an_ended_session_are_in_the_audit_log() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    let sso = sso_login(&state).await;
    let admin = password_login(&state).await;
    let before = audit_lines(&state, &admin).await.len();

    // A confirmed session without a change is not worth an entry.
    check_after(&state, SSO_CHECK_INTERVAL).await;
    *idp.groups.lock().unwrap() = vec![VIEWER_GROUP.to_string()];
    check_after(&state, SSO_CHECK_INTERVAL * 2).await;
    assert_eq!(session_role(&state, &sso).await, "viewer");
    idp.groups.lock().unwrap().clear();
    check_after(&state, SSO_CHECK_INTERVAL * 3).await;
    assert_eq!(session_role(&state, &sso).await, "");
    let again = sso_login_as(&state, &idp, MEMBER_GROUP).await;
    idp.refresh.lock().unwrap().failure = Some((400, "invalid_grant"));
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &again).await, "");

    let recorded = audit_lines(&state, &admin).await.split_off(before);
    let recorded: Vec<_> = recorded
        .iter()
        .filter(|line| !line.contains(" sign_in "))
        .collect();
    assert_eq!(
        recorded,
        [
            "- user_changed success example.user method=sso, role=member->viewer",
            "- sso_session_ended success example.user reason=no_group",
            "- user_changed success example.user method=sso, role=viewer->member",
            "- sso_session_ended success example.user reason=refused",
        ]
    );
}

async fn sso_login_as(state: &AppState, idp: &MockIdp, group: &str) -> String {
    *idp.groups.lock().unwrap() = vec![group.to_string()];
    sso_login(state).await
}

#[tokio::test]
async fn the_last_administrator_keeps_the_role() {
    let (idp, _dir, state) = checked_provider(&[ADMIN_GROUP]).await;
    admin_with_both(&state).await;
    let sso = sso_login(&state).await;
    *idp.groups.lock().unwrap() = vec![MEMBER_GROUP.to_string()];
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "admin");
}

#[tokio::test]
async fn a_refused_refresh_token_ends_the_session() {
    for refusal in [(400, "invalid_grant"), (403, "access_denied")] {
        let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
        let sso = sso_login(&state).await;
        idp.refresh.lock().unwrap().failure = Some(refusal);
        check_after(&state, SSO_CHECK_INTERVAL).await;
        assert_eq!(session_role(&state, &sso).await, "", "{refusal:?}");
    }
}

#[tokio::test]
async fn a_provider_without_an_answer_ends_the_session_only_after_a_day() {
    for failure in [(503, "server_error"), (401, "invalid_client")] {
        let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
        let sso = sso_login(&state).await;
        idp.refresh.lock().unwrap().failure = Some(failure);
        check_after(&state, SSO_CHECK_INTERVAL).await;
        assert_eq!(session_role(&state, &sso).await, "member", "{failure:?}");

        // One answer in between starts the day anew.
        idp.refresh.lock().unwrap().failure = None;
        check_after(&state, SSO_CHECK_INTERVAL * 2).await;
        idp.refresh.lock().unwrap().failure = Some(failure);
        check_after(&state, SSO_UNCONFIRMED_TTL + SSO_CHECK_INTERVAL).await;
        assert_eq!(session_role(&state, &sso).await, "member", "{failure:?}");
        check_after(&state, SSO_UNCONFIRMED_TTL + SSO_CHECK_INTERVAL * 3).await;
        assert_eq!(session_role(&state, &sso).await, "", "{failure:?}");
    }
}

#[tokio::test]
async fn an_unreachable_provider_keeps_the_session_for_now() {
    let (_idp, _dir, mut state) = checked_provider(&[MEMBER_GROUP]).await;
    let sso = sso_login(&state).await;
    let gone = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let issuer = format!("http://{}", gone.local_addr().unwrap());
    drop(gone);
    state.oidc_env = Some(oidc_group_config(&issuer, ADMIN_GROUP, MEMBER_GROUP));
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "member");
}

#[tokio::test]
async fn groups_that_cannot_be_read_do_not_count_as_none() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    let sso = sso_login(&state).await;
    {
        let mut rules = idp.refresh.lock().unwrap();
        rules.groups_only_in_userinfo = true;
        rules.userinfo_down = true;
    }
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "member");

    // The rotated token of that check was kept, so the next one works.
    idp.refresh.lock().unwrap().userinfo_down = false;
    check_after(&state, SSO_CHECK_INTERVAL * 2).await;
    assert_eq!(session_role(&state, &sso).await, "member");
    idp.groups.lock().unwrap().clear();
    check_after(&state, SSO_CHECK_INTERVAL * 3).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

#[tokio::test]
async fn an_answer_for_another_subject_ends_the_session() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    let sso = sso_login(&state).await;
    idp.refresh.lock().unwrap().other_subject = Some("someone-else");
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

#[tokio::test]
async fn without_a_refresh_token_the_session_ends_after_twelve_hours() {
    let (idp, _dir, state) = checked_provider(&[ADMIN_GROUP]).await;
    idp.refresh.lock().unwrap().enabled = false;
    let password = admin_with_both(&state).await;
    let sso = sso_login(&state).await;
    check_after(&state, SSO_UNCHECKED_TTL - SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "admin");
    check_after(&state, SSO_UNCHECKED_TTL).await;
    assert_eq!(session_role(&state, &sso).await, "");
    assert_eq!(session_role(&state, &password).await, "admin");
}

#[tokio::test]
async fn with_a_list_a_successful_refresh_is_enough() {
    let (issuer, idp) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    {
        let mut rules = idp.refresh.lock().unwrap();
        rules.enabled = true;
        rules.userinfo_down = true;
    }
    let (_dir, state) =
        setup_state_with_oidc(Some(oidc_config(&issuer, ALLOWED_SUB, ALLOWED_EMAIL)));
    setup_unlock_and_logout(&state).await;
    let sso = sso_login(&state).await;
    check_after(&state, SSO_CHECK_INTERVAL).await;
    check_after(&state, SSO_UNCONFIRMED_TTL).await;
    assert_eq!(session_role(&state, &sso).await, "admin");
    idp.refresh.lock().unwrap().failure = Some((400, "invalid_grant"));
    check_after(&state, SSO_UNCONFIRMED_TTL + SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

#[tokio::test]
async fn a_user_who_may_not_use_sso_any_more_loses_the_session() {
    let (_idp, _dir, state) = checked_provider(&[ADMIN_GROUP]).await;
    let password = admin_with_both(&state).await;
    let sso = sso_login(&state).await;
    // Behind the back of the API, which ends the sessions of a changed user itself.
    let ledger = state.vault.ledger().unwrap();
    ledger
        .lock()
        .unwrap()
        .execute("UPDATE users SET auth_mode = 'local'", [])
        .unwrap();
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "");
    assert_eq!(session_role(&state, &password).await, "admin");
}

/// Hold back the provider's answer to a check while `meanwhile` runs.
async fn check_during<F: std::future::Future<Output = ()>>(
    idp: &MockIdp,
    state: &AppState,
    meanwhile: F,
) {
    let gate = idp.token_gate.clone();
    // Each sign-in has left a permit behind.
    let _ = tokio::time::timeout(Duration::from_millis(10), idp.token_asked.notified()).await;
    let closed = gate.write().await;
    let check = tokio::spawn({
        let state = state.clone();
        async move { check_after(&state, SSO_CHECK_INTERVAL).await }
    });
    idp.token_asked.notified().await;
    meanwhile.await;
    drop(closed);
    check.await.unwrap();
}

#[tokio::test]
async fn a_check_does_not_bring_back_a_session_that_ended_meanwhile() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    let sso = sso_login(&state).await;
    check_during(&idp, &state, async {
        // The ledger is free while the provider takes its time.
        assert_eq!(session_role(&state, &sso).await, "member");
        request(state.clone(), "POST", "/api/auth/logout", None, Some(&sso)).await;
    })
    .await;
    assert_eq!(session_role(&state, &sso).await, "");

    let sso = sso_login(&state).await;
    check_during(&idp, &state, async {
        state.sessions.clear_all();
        state.vault.lock().unwrap();
    })
    .await;
    password_login(&state).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

/// A provider and a server on which an administrator has entered it. Returns the
/// SSO session of that administrator.
async fn provider_in_the_settings() -> (MockIdp, tempfile::TempDir, AppState, String) {
    let groups = vec![ADMIN_GROUP.to_string()];
    let (issuer, idp) =
        start_mock_idp_with_groups("checked-subject", "checked@example.com", true, groups).await;
    idp.refresh.lock().unwrap().enabled = true;
    let (dir, state) = setup_state();
    setup_unlock_and_logout(&state).await;
    let password = password_login(&state).await;
    save_provider(&state, provider_form(&issuer), &password).await;
    let sso = sso_login(&state).await;
    (idp, dir, state, sso)
}

async fn save_provider(state: &AppState, form: Value, cookie: &str) {
    let saved = request(
        state.clone(),
        "PUT",
        "/api/admin/sso",
        Some(form),
        Some(cookie),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
}

#[tokio::test]
async fn a_check_that_began_under_old_rules_changes_nothing() {
    let (idp, _dir, state, sso) = provider_in_the_settings().await;
    // The administrator swaps the groups in the very session that is being checked.
    let mut swapped = provider_form(&idp.issuer);
    swapped["adminGroups"] = json!(["other-admins"]);
    swapped["memberGroups"] = json!([ADMIN_GROUP]);
    check_during(&idp, &state, save_provider(&state, swapped, &sso)).await;
    assert_eq!(session_role(&state, &sso).await, "admin");

    // The next check applies the new rules, with the token that was rotated meanwhile.
    check_after(&state, SSO_CHECK_INTERVAL * 2).await;
    assert_eq!(session_role(&state, &sso).await, "member");
}

#[tokio::test]
async fn a_refresh_token_is_never_sent_to_another_provider() {
    let (_idp, _dir, state, sso) = provider_in_the_settings().await;
    let (new_issuer, new_idp) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    save_provider(&state, provider_form(&new_issuer), &sso).await;

    // The administrator stays signed in, but nobody can check that session.
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "admin");
    let asked = new_idp.token_asked.notified();
    assert!(tokio::time::timeout(Duration::from_millis(50), asked)
        .await
        .is_err());
    check_after(&state, SSO_UNCHECKED_TTL).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

#[tokio::test]
async fn a_refresh_token_left_by_another_device_is_not_sent_to_another_provider() {
    let (idp, _dir, state, laptop) = provider_in_the_settings().await;
    act_like_dex(&idp);
    sso_login(&state).await;
    let (new_issuer, new_idp) = start_mock_idp(ALLOWED_SUB, ALLOWED_EMAIL, true).await;
    save_provider(&state, provider_form(&new_issuer), &laptop).await;

    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &laptop).await, "admin");
    let asked = new_idp.token_asked.notified();
    assert!(tokio::time::timeout(Duration::from_millis(50), asked)
        .await
        .is_err());
}

/// Let the provider list `offline_access`, and only give a refresh token for it.
fn need_offline_access(idp: &MockIdp) {
    let mut rules = idp.refresh.lock().unwrap();
    rules.scopes_supported = vec!["openid", "offline_access"];
    rules.needs_offline_access = true;
}

/// Let the provider keep only the latest refresh token of a person.
fn act_like_dex(idp: &MockIdp) {
    need_offline_access(idp);
    idp.refresh.lock().unwrap().like_dex = true;
}

const PLAIN_SCOPES: &str = "openid profile email groups";
const OFFLINE_SCOPES: &str = "openid profile email groups offline_access";

#[tokio::test]
async fn offline_access_is_asked_for_at_once_when_the_provider_lists_it() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    sso_login(&state).await;

    // Even if a refresh token would come without it, as at Pocket ID.
    idp.refresh.lock().unwrap().scopes_supported = vec!["openid", "offline_access"];
    sso_login(&state).await;
    need_offline_access(&idp);
    let sso = sso_login(&state).await;
    assert_eq!(
        idp.refresh.lock().unwrap().asked_scopes,
        [PLAIN_SCOPES, OFFLINE_SCOPES, OFFLINE_SCOPES]
    );
    check_after(&state, SSO_CHECK_INTERVAL).await;
    check_after(&state, SSO_UNCHECKED_TTL).await;
    assert_eq!(session_role(&state, &sso).await, "member");
}

#[tokio::test]
async fn a_checked_session_lasts_for_thirty_days() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    need_offline_access(&idp);
    let sso = sso_login(&state).await;
    let half_day = SSO_UNCONFIRMED_TTL / 2;
    for half_days in 1..60 {
        check_after(&state, half_day * half_days).await;
    }
    assert_eq!(session_role(&state, &sso).await, "member");
    check_after(&state, half_day * 60).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

#[tokio::test]
async fn a_client_that_may_not_use_offline_access_still_signs_in() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    need_offline_access(&idp);
    idp.refresh.lock().unwrap().refuses_offline_access = true;
    let asked = request(state.clone(), "GET", "/api/auth/oidc/start", None, None).await;
    assert!(asked.location().contains("offline_access"));
    let refused = callback_path(&follow_idp_redirect(&asked.location()).await);
    let forged = request(state.clone(), "GET", &refused, None, None).await;
    assert_eq!(forged.location(), "/?oidc_error=provider");

    let cookie = asked.cookie_header();
    let again = request(state.clone(), "GET", &refused, None, Some(&cookie)).await;
    assert!(!again.location().contains("offline_access"));
    let finish = follow_to_provider(&state, &again).await;
    assert_eq!(finish.location(), "/");
    assert_eq!(
        session_role(&state, &session_cookie(&finish)).await,
        "member"
    );
}

#[tokio::test]
async fn a_second_device_keeps_the_first_one_signed_in_when_one_token_is_kept() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    act_like_dex(&idp);
    let laptop = sso_login(&state).await;
    let phone = sso_login(&state).await;
    for checks in 1..60 {
        check_after(&state, SSO_CHECK_INTERVAL * checks).await;
    }
    assert_eq!(session_role(&state, &laptop).await, "member");
    assert_eq!(session_role(&state, &phone).await, "member");

    // What the check of the phone finds out also counts for the laptop.
    idp.groups.lock().unwrap().clear();
    check_after(&state, SSO_CHECK_INTERVAL * 60).await;
    assert_eq!(session_role(&state, &laptop).await, "");
    assert_eq!(session_role(&state, &phone).await, "");
}

#[tokio::test]
async fn a_person_who_is_locked_out_loses_every_device_at_the_next_check() {
    for dex in [true, false] {
        for refusal in [(400, "invalid_grant"), (403, "access_denied")] {
            let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
            need_offline_access(&idp);
            idp.refresh.lock().unwrap().like_dex = dex;
            let devices = [
                sso_login(&state).await,
                sso_login(&state).await,
                sso_login(&state).await,
            ];
            idp.refresh.lock().unwrap().failure = Some(refusal);
            check_after(&state, SSO_CHECK_INTERVAL).await;
            for device in &devices {
                let role = session_role(&state, device).await;
                assert_eq!(role, "", "dex: {dex}, {refusal:?}");
            }
        }
    }
}

#[tokio::test]
async fn the_first_device_is_still_checked_after_the_second_one_signs_out() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    act_like_dex(&idp);
    let laptop = sso_login(&state).await;
    let phone = sso_login(&state).await;
    request(
        state.clone(),
        "POST",
        "/api/auth/logout",
        None,
        Some(&phone),
    )
    .await;
    assert_eq!(session_role(&state, &phone).await, "");
    check_after(&state, SSO_CHECK_INTERVAL).await;
    check_after(&state, SSO_UNCHECKED_TTL).await;
    assert_eq!(session_role(&state, &laptop).await, "member");

    idp.refresh.lock().unwrap().failure = Some((400, "invalid_grant"));
    check_after(&state, SSO_UNCHECKED_TTL + SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &laptop).await, "");
}

#[tokio::test]
async fn a_second_device_does_not_save_a_session_that_the_provider_has_ended() {
    // Someone signs out everywhere at the provider, because the first device is
    // lost, and signs in again on another one before the next check.
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    need_offline_access(&idp);
    let lost = sso_login(&state).await;
    idp.refresh.lock().unwrap().live.clear();
    let phone = sso_login(&state).await;
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &lost).await, "");
    assert_eq!(session_role(&state, &phone).await, "member");
}

#[tokio::test]
async fn a_refresh_that_does_not_mention_groups_does_not_count_as_none() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    let sso = sso_login(&state).await;
    {
        let mut rules = idp.refresh.lock().unwrap();
        rules.no_id_token = true;
        rules.userinfo_without_groups = true;
    }
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "member");

    // Without an ID token, an empty list in userinfo is an answer.
    idp.refresh.lock().unwrap().userinfo_without_groups = false;
    idp.groups.lock().unwrap().clear();
    check_after(&state, SSO_CHECK_INTERVAL * 2).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

async fn turn_sso(state: &AppState, on: bool, cookie: &str) {
    let body = json!({
        "oidcEnabled": on,
        "refreshIntervalHours": 0,
        "snapshotEnabled": false,
        "snapshotTime": "22:30",
        "snapshotTz": "Europe/Zurich"
    });
    let saved = request(
        state.clone(),
        "PUT",
        "/api/admin/settings",
        Some(body),
        Some(cookie),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
}

#[tokio::test]
async fn while_sso_is_off_no_role_changes_and_the_sessions_run_out() {
    let (idp, _dir, state) = checked_provider(&[MEMBER_GROUP]).await;
    let password = password_login(&state).await;
    let sso = sso_login(&state).await;
    *idp.groups.lock().unwrap() = vec![ADMIN_GROUP.to_string()];

    // Turned off while the provider answers.
    check_during(&idp, &state, turn_sso(&state, false, &password)).await;
    assert_eq!(session_role(&state, &sso).await, "member");
    idp.refresh.lock().unwrap().failure = Some((400, "invalid_grant"));
    check_after(&state, SSO_CHECK_INTERVAL * 2).await;
    assert_eq!(session_role(&state, &sso).await, "member");

    idp.refresh.lock().unwrap().failure = None;
    turn_sso(&state, true, &password).await;
    check_after(&state, SSO_CHECK_INTERVAL * 3).await;
    assert_eq!(session_role(&state, &sso).await, "admin");

    turn_sso(&state, false, &password).await;
    check_after(&state, SSO_UNCONFIRMED_TTL + SSO_CHECK_INTERVAL * 4).await;
    // Only a check removes them by the time of this test.
    turn_sso(&state, true, &password).await;
    check_after(&state, SSO_UNCONFIRMED_TTL + SSO_CHECK_INTERVAL * 4).await;
    assert_eq!(session_role(&state, &sso).await, "");
}

#[tokio::test]
async fn a_mistyped_admin_group_is_refused_when_only_sso_opens_the_ledger() {
    let (idp, dir, state, sso) = provider_in_the_settings().await;
    let mut mistyped = provider_form(&idp.issuer);
    mistyped["adminGroups"] = json!(["kinworth-admin"]);
    let save = |form: &Value| {
        let form = Some(form.clone());
        request(state.clone(), "PUT", "/api/admin/sso", form, Some(&sso))
    };

    // OpenBao opens the ledger, and no administrator has a password.
    let openbao = json!({
        "enabled": true,
        "address": "http://127.0.0.1:1",
        "mount": "secret",
        "secret_path": "kinworth/vault-key",
        "auth_mode": "token",
        "token": "example-token"
    });
    std::fs::write(
        dir.path().join("kinworth.openbao.json"),
        openbao.to_string(),
    )
    .unwrap();
    let change_users = |sql: &str| {
        let ledger = state.vault.ledger().unwrap();
        ledger.lock().unwrap().execute(sql, []).unwrap();
    };
    change_users("UPDATE users SET password_hash = NULL");
    let refused = save(&mistyped).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.body);
    assert_eq!(refused.body["code"], "admin_groups_lockout");

    // Groups that keep the caller an administrator are fine.
    let mut more = provider_form(&idp.issuer);
    more["adminGroups"] = json!([ADMIN_GROUP, "other-admins"]);
    let saved = save(&more).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    check_after(&state, SSO_CHECK_INTERVAL).await;
    assert_eq!(session_role(&state, &sso).await, "admin");

    // So is a typo, when somebody can still sign in with a password.
    change_users("UPDATE users SET password_hash = 'hash' WHERE auth_mode = 'local'");
    let saved = save(&mistyped).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
}
