//! Blocking HTTP used by the free market-data providers.
//!
//! Tests inject a fake client. Production uses [`UreqHttp`].
//! Transient network failures, HTTP 429, and 5xx responses are retried a
//! bounded number of times with a short backoff.

use std::time::Duration;

use crate::error::{Error, Result};

/// Extra attempts after the first try for a transient market-data request.
pub const MARKET_HTTP_RETRIES: usize = 2;

/// Delay before the first retry.
pub const MARKET_HTTP_RETRY_DELAY_MS: [u64; MARKET_HTTP_RETRIES] = [300, 800];

/// One HTTP response. Status is kept so callers can back off on 429.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

impl HttpResponse {
    /// The body of a 2xx response. Any other status is an error of `provider`.
    pub(crate) fn ok_body(self, provider: &'static str) -> Result<String> {
        if (200..300).contains(&self.status) {
            return Ok(self.body);
        }
        Err(Error::Provider {
            provider,
            message: format!("HTTP {}", self.status),
        })
    }

    /// [`Self::ok_body`] that names HTTP 429 a rate limit.
    pub(crate) fn ok_body_or_rate_limited(self, provider: &'static str) -> Result<String> {
        if self.status == 429 {
            return Err(Error::Provider {
                provider,
                message: "rate limited".to_string(),
            });
        }
        self.ok_body(provider)
    }
}

/// Minimal GET/POST client. Implementations must not log response bodies.
pub trait MarketHttp {
    fn get(&self, url: &str) -> Result<HttpResponse>;
    fn post_json(&self, url: &str, body: &str) -> Result<HttpResponse>;
}

impl<H> MarketHttp for &H
where
    H: MarketHttp + ?Sized,
{
    fn get(&self, url: &str) -> Result<HttpResponse> {
        H::get(self, url)
    }

    fn post_json(&self, url: &str, body: &str) -> Result<HttpResponse> {
        H::post_json(self, url, body)
    }
}

/// True for statuses that are worth retrying: rate limits and server errors.
pub fn is_transient_status(status: u16) -> bool {
    status == 429 || (500..600).contains(&status)
}

/// GET with bounded retries on network errors, timeouts, HTTP 429, and 5xx.
pub fn get_retrying(http: &(impl MarketHttp + ?Sized), url: &str) -> Result<HttpResponse> {
    retry_request(|| http.get(url))
}

/// [`get_retrying`] that returns the body of a 2xx response.
pub(crate) fn get_ok(
    http: &(impl MarketHttp + ?Sized),
    provider: &'static str,
    url: &str,
) -> Result<String> {
    get_retrying(http, url)?.ok_body(provider)
}

/// POST with the same transient retry policy as [`get_retrying`].
pub fn post_json_retrying(
    http: &(impl MarketHttp + ?Sized),
    url: &str,
    body: &str,
) -> Result<HttpResponse> {
    retry_request(|| http.post_json(url, body))
}

fn retry_request(mut send: impl FnMut() -> Result<HttpResponse>) -> Result<HttpResponse> {
    let mut last_error = None;
    let mut last_response = None;
    for attempt in 0..=MARKET_HTTP_RETRIES {
        if attempt > 0 {
            retry_pause(MARKET_HTTP_RETRY_DELAY_MS[attempt - 1]);
        }
        match send() {
            Ok(response)
                if is_transient_status(response.status) && attempt < MARKET_HTTP_RETRIES =>
            {
                last_response = Some(response);
            }
            Ok(response) => return Ok(response),
            Err(err) if attempt < MARKET_HTTP_RETRIES => {
                last_error = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    if let Some(response) = last_response {
        Ok(response)
    } else {
        Err(last_error.unwrap_or_else(|| Error::Provider {
            provider: "http",
            message: "market-data request failed".to_string(),
        }))
    }
}

fn retry_pause(delay_ms: u64) {
    if cfg!(test) {
        return;
    }
    polite_pause(Duration::from_millis(delay_ms));
}

/// Browser-like User-Agent used for free public market-data pages.
pub const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36";

/// Per-request timeout for market-data HTTP calls.
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

/// Production client with a short timeout and a browser-like User-Agent.
#[derive(Debug, Clone)]
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqHttp {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(HTTP_TIMEOUT))
            .user_agent(BROWSER_USER_AGENT)
            .max_redirects(5)
            .http_status_as_error(false)
            .proxy(None)
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl MarketHttp for UreqHttp {
    fn get(&self, url: &str) -> Result<HttpResponse> {
        read_response(self.agent.get(url).call())
    }

    fn post_json(&self, url: &str, body: &str) -> Result<HttpResponse> {
        read_response(
            self.agent
                .post(url)
                .header("Content-Type", "application/json")
                .send(body),
        )
    }
}

fn read_response(
    result: std::result::Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<HttpResponse> {
    let provider_error = |err: ureq::Error| Error::Provider {
        provider: "http",
        message: err.to_string(),
    };
    let mut response = result.map_err(provider_error)?;
    let body = response
        .body_mut()
        .read_to_string()
        .map_err(provider_error)?;
    Ok(HttpResponse {
        status: response.status().as_u16(),
        body,
    })
}

/// Sleep used between polite sequential market-data requests.
pub fn polite_pause(delay: Duration) {
    if !delay.is_zero() {
        std::thread::sleep(delay);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[derive(Clone)]
    enum Scripted {
        Status(u16),
        Timeout,
    }

    struct ScriptedHttp {
        gets: Cell<u32>,
        posts: Cell<u32>,
        get_results: Vec<Scripted>,
        post_results: Vec<Scripted>,
    }

    impl MarketHttp for ScriptedHttp {
        fn get(&self, _url: &str) -> Result<HttpResponse> {
            let index = self.gets.get() as usize;
            self.gets.set(self.gets.get() + 1);
            scripted_result(
                self.get_results
                    .get(index)
                    .or_else(|| self.get_results.last())
                    .unwrap(),
            )
        }

        fn post_json(&self, _url: &str, _body: &str) -> Result<HttpResponse> {
            let index = self.posts.get() as usize;
            self.posts.set(self.posts.get() + 1);
            scripted_result(
                self.post_results
                    .get(index)
                    .or_else(|| self.post_results.last())
                    .unwrap(),
            )
        }
    }

    fn scripted_result(scripted: &Scripted) -> Result<HttpResponse> {
        match scripted {
            Scripted::Status(status) => Ok(HttpResponse {
                status: *status,
                body: "ok".to_string(),
            }),
            Scripted::Timeout => Err(Error::Provider {
                provider: "http",
                message: "timed out".to_string(),
            }),
        }
    }

    #[test]
    fn retries_timeouts_and_5xx_then_succeeds() {
        let http = ScriptedHttp {
            gets: Cell::new(0),
            posts: Cell::new(0),
            get_results: vec![
                Scripted::Timeout,
                Scripted::Status(503),
                Scripted::Status(200),
            ],
            post_results: vec![Scripted::Status(200)],
        };
        let response = get_retrying(&http, "https://example.test/quote").unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(http.gets.get(), 3);
    }

    #[test]
    fn retries_429_then_returns_the_last_status() {
        let http = ScriptedHttp {
            gets: Cell::new(0),
            posts: Cell::new(0),
            get_results: vec![
                Scripted::Status(429),
                Scripted::Status(429),
                Scripted::Status(429),
            ],
            post_results: vec![Scripted::Status(200)],
        };
        let response = get_retrying(&http, "https://example.test/fx").unwrap();
        assert_eq!(response.status, 429);
        assert_eq!(http.gets.get(), 3);
    }

    #[test]
    fn does_not_retry_client_errors() {
        let http = ScriptedHttp {
            gets: Cell::new(0),
            posts: Cell::new(0),
            get_results: vec![Scripted::Status(404), Scripted::Status(200)],
            post_results: vec![Scripted::Status(200)],
        };
        let response = get_retrying(&http, "https://example.test/missing").unwrap();
        assert_eq!(response.status, 404);
        assert_eq!(http.gets.get(), 1);
    }

    #[test]
    fn retries_transient_post_failures() {
        let http = ScriptedHttp {
            gets: Cell::new(0),
            posts: Cell::new(0),
            get_results: vec![Scripted::Status(200)],
            post_results: vec![Scripted::Timeout, Scripted::Status(200)],
        };
        let response = post_json_retrying(&http, "https://example.test/map", "{}").unwrap();
        assert_eq!(response.status, 200);
        assert_eq!(http.posts.get(), 2);
    }

    #[test]
    fn only_a_2xx_response_has_an_ok_body() {
        let answer = |status| HttpResponse {
            status,
            body: "ok".to_string(),
        };
        let plain = |status| {
            answer(status)
                .ok_body("test")
                .map_err(|err| err.to_string())
        };
        let limited = |status| {
            answer(status)
                .ok_body_or_rate_limited("test")
                .map_err(|err| err.to_string())
        };
        assert_eq!(plain(204).unwrap(), "ok");
        assert_eq!(limited(200).unwrap(), "ok");
        assert!(plain(429).unwrap_err().contains("HTTP 429"));
        assert!(limited(429).unwrap_err().contains("rate limited"));
        assert!(limited(302).unwrap_err().contains("HTTP 302"));
    }
}
