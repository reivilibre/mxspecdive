//! A deliberately slow, polite HTTP client for forge APIs: a pause between
//! requests, conditional requests where possible, and backing off when the
//! rate limit runs low.

use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// Requests left at which we stop rather than eat into what other users of
/// the token (or the next run) need.
const RATE_LIMIT_RESERVE: u64 = 100;

/// Longest we'll sleep waiting for a rate limit to reset.
const MAX_RESET_WAIT: Duration = Duration::from_secs(15 * 60);

const RETRIES: u32 = 3;

pub struct Http {
    agent: ureq::Agent,
    delay: Duration,
    last_request: Option<Instant>,
}

pub enum Fetched {
    /// The `If-None-Match` ETag still matches.
    NotModified,
    Body {
        json: Value,
        etag: Option<String>,
        /// The `rel="next"` URL from the `Link` header.
        next: Option<String>,
    },
}

/// The rate limit is nearly spent: stop early and pick up next run.
#[derive(Debug)]
pub struct RateLimitLow;

impl std::fmt::Display for RateLimitLow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "API rate limit nearly spent; stopping early")
    }
}

impl std::error::Error for RateLimitLow {}

impl Http {
    pub fn new(user_agent: &str, delay: Duration) -> Http {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .user_agent(user_agent)
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .into();
        Http {
            agent,
            delay,
            last_request: None,
        }
    }

    fn pause(&mut self) {
        if let Some(last) = self.last_request {
            let elapsed = last.elapsed();
            if elapsed < self.delay {
                sleep(self.delay - elapsed);
            }
        }
        self.last_request = Some(Instant::now());
    }

    pub fn get_json(
        &mut self,
        url: &str,
        headers: &[(&str, String)],
        etag: Option<&str>,
    ) -> Result<Fetched> {
        for attempt in 0..=RETRIES {
            self.pause();
            let mut request = self.agent.get(url);
            for (name, value) in headers {
                request = request.header(*name, value);
            }
            if let Some(etag) = etag {
                request = request.header("If-None-Match", etag);
            }
            let mut response = request.call().with_context(|| format!("GET {url}"))?;
            let status = response.status().as_u16();
            if status == 304 {
                return Ok(Fetched::NotModified);
            }
            if self.should_retry(status, response.headers(), attempt)? {
                continue;
            }
            if !(200..300).contains(&status) {
                let body = response.body_mut().read_to_string().unwrap_or_default();
                bail!("GET {url}: HTTP {status}: {}", truncate(&body, 500));
            }
            let etag = header(response.headers(), "etag");
            let next = header(response.headers(), "link").and_then(|l| next_link(&l));
            let json = response
                .body_mut()
                .with_config()
                .limit(64 * 1024 * 1024)
                .read_json::<Value>()
                .with_context(|| format!("decoding GET {url}"))?;
            return Ok(Fetched::Body { json, etag, next });
        }
        unreachable!("the last attempt always returns")
    }

    pub fn post_json(
        &mut self,
        url: &str,
        headers: &[(&str, String)],
        body: &Value,
    ) -> Result<Value> {
        for attempt in 0..=RETRIES {
            self.pause();
            let mut request = self.agent.post(url);
            for (name, value) in headers {
                request = request.header(*name, value);
            }
            let mut response = request
                .send_json(body)
                .with_context(|| format!("POST {url}"))?;
            let status = response.status().as_u16();
            if self.should_retry(status, response.headers(), attempt)? {
                continue;
            }
            if !(200..300).contains(&status) {
                let body = response.body_mut().read_to_string().unwrap_or_default();
                bail!("POST {url}: HTTP {status}: {}", truncate(&body, 500));
            }
            return response
                .body_mut()
                .with_config()
                .limit(64 * 1024 * 1024)
                .read_json::<Value>()
                .with_context(|| format!("decoding POST {url}"));
        }
        unreachable!("the last attempt always returns")
    }

    /// Handles rate limiting and transient errors. Returns whether to retry.
    fn should_retry(
        &self,
        status: u16,
        headers: &ureq::http::HeaderMap,
        attempt: u32,
    ) -> Result<bool> {
        let remaining =
            header(headers, "x-ratelimit-remaining").and_then(|v| v.parse::<u64>().ok());
        let limited = status == 429 || (status == 403 && remaining == Some(0));
        if limited {
            if attempt == RETRIES {
                return Err(RateLimitLow.into());
            }
            let wait = if let Some(seconds) =
                header(headers, "retry-after").and_then(|v| v.parse::<u64>().ok())
            {
                Duration::from_secs(seconds)
            } else if let Some(reset) =
                header(headers, "x-ratelimit-reset").and_then(|v| v.parse::<u64>().ok())
            {
                let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
                Duration::from_secs(reset.saturating_sub(now) + 5)
            } else {
                Duration::from_secs(60)
            };
            if wait > MAX_RESET_WAIT {
                return Err(RateLimitLow.into());
            }
            log::warn!("rate limited; waiting {}s", wait.as_secs());
            sleep(wait);
            return Ok(true);
        }
        if status >= 500 && attempt < RETRIES {
            let wait = Duration::from_secs(10 * 2u64.pow(attempt));
            log::warn!("HTTP {status}; retrying in {}s", wait.as_secs());
            sleep(wait);
            return Ok(true);
        }
        if (200..300).contains(&status)
            && let Some(remaining) = remaining
            && remaining < RATE_LIMIT_RESERVE
        {
            return Err(RateLimitLow.into());
        }
        Ok(false)
    }
}

fn header(headers: &ureq::http::HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

/// Extracts the `rel="next"` URL from a `Link` header.
fn next_link(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (url, params) = part.split_once(';')?;
        params
            .split(';')
            .any(|p| p.trim() == "rel=\"next\"")
            .then(|| {
                url.trim()
                    .trim_start_matches('<')
                    .trim_end_matches('>')
                    .to_owned()
            })
    })
}

pub fn truncate(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_owned(),
    }
}

/// Whether an error is (or wraps) [`RateLimitLow`].
pub fn is_rate_limited(error: &anyhow::Error) -> bool {
    error.downcast_ref::<RateLimitLow>().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_next_link() {
        let link = r#"<https://api.github.com/x?page=2>; rel="next", <https://api.github.com/x?page=9>; rel="last""#;
        assert_eq!(
            next_link(link).as_deref(),
            Some("https://api.github.com/x?page=2")
        );
        assert_eq!(next_link(r#"<https://a/?page=1>; rel="prev""#), None);
    }

    #[test]
    fn truncates_by_characters() {
        assert_eq!(truncate("héllo", 2), "hé…");
        assert_eq!(truncate("hi", 2), "hi");
    }
}
