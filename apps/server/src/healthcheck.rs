//! `--healthcheck`: ask the server on this machine whether it answers.

use std::net::SocketAddr;
use std::time::Duration;

/// Exit code for the container health check: 0 when the server answers.
pub fn run_healthcheck(bind: &str) -> i32 {
    let Ok(bind) = bind.parse::<SocketAddr>() else {
        return 1;
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(3)))
        .proxy(None)
        .build()
        .into();
    let answer = agent
        .get(&health_url(bind))
        .call()
        .and_then(|mut response| response.body_mut().read_to_string());
    i32::from(!answer.is_ok_and(|body| is_kinworth(&body)))
}

/// Another program on the same port also answers, but not with this.
fn is_kinworth(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body)
        .is_ok_and(|view| view["ok"] == true && view["vaultKeyMode"].is_string())
}

/// A server on all addresses is asked through the loopback address.
fn health_url(mut bind: SocketAddr) -> String {
    if bind.ip().is_unspecified() {
        bind.set_ip(match bind {
            SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
            SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
        });
    }
    format!("http://{bind}/api/health")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_the_address_the_server_listens_on() {
        let url = |bind: &str| health_url(bind.parse().unwrap());
        assert_eq!(url("0.0.0.0:9000"), "http://127.0.0.1:9000/api/health");
        assert_eq!(url("192.0.2.7:8080"), "http://192.0.2.7:8080/api/health");
        assert_eq!(url("[::]:8080"), "http://[::1]:8080/api/health");
    }

    #[test]
    fn accepts_only_an_answer_from_this_server() {
        assert!(is_kinworth(
            r#"{"ok":true,"vaultKeyMode":"local_password"}"#
        ));
        assert!(!is_kinworth(r#"{"ok":true}"#));
        assert!(!is_kinworth("<!doctype html>"));
    }

    #[test]
    fn fails_without_a_server_or_with_a_bad_address() {
        assert_eq!(run_healthcheck("127.0.0.1:1"), 1);
        assert_eq!(run_healthcheck("nonsense"), 1);
    }
}
