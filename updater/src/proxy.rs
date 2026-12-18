//! The authenticating LLM proxy. The agent in the playpen only ever holds a
//! random phantom token for this run; the proxy swaps it for the real API key
//! on the way out, only forwards LLM API calls to the one configured
//! upstream, and enforces this run's budget (in memory): past the budget no
//! new jobs start, but running agents may finish, up to a hard limit 20%
//! above it. It also tags every
//! request with one session ID per run, which OpenCode Go requires.
//!
//! So a prompt-injected agent can't steal the key, can't use the proxy to
//! reach anything else, and can't run up an unbounded bill.

use std::io::Read;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use serde_json::Value;

use crate::config::{Budget, LlmProtocol, LlmSecrets};

/// API paths (relative to the upstream base URL) the agent may call.
const ALLOWED_PATHS: [&str; 5] = [
    "/chat/completions",
    "/responses",
    "/messages",
    "/messages/count_tokens",
    "/models",
];

const MAX_REQUEST_BYTES: u64 = 32 * 1024 * 1024;

/// Request headers passed upstream. Everything else, notably any
/// credentials the agent sends, is dropped.
const FORWARDED_HEADERS: [&str; 5] = [
    "content-type",
    "accept",
    "anthropic-version",
    "anthropic-beta",
    "openai-beta",
];

/// The default has no budget at all, for runs that make no LLM calls.
#[derive(Debug, Default)]
pub struct Usage {
    pub tokens: AtomicU64,
    pub requests: AtomicU64,
    max_tokens: u64,
    max_requests: u64,
    tally: Mutex<Tally>,
}

/// How far past the budget running agents may go to finish: 20% more.
fn hard_limit(max: u64) -> u64 {
    max.saturating_add(max / 5)
}

impl Usage {
    /// Why the budget (the soft limit) is spent, if it is: no new jobs may
    /// start, but running ones may finish.
    pub fn exhaustion(&self) -> Option<String> {
        let tokens = self.tokens.load(Ordering::Relaxed);
        if tokens >= self.max_tokens {
            return Some(format!(
                "token budget spent ({tokens}/{} tokens)",
                self.max_tokens
            ));
        }
        let requests = self.requests.load(Ordering::Relaxed);
        if requests >= self.max_requests {
            return Some(format!(
                "request budget spent ({requests}/{} requests)",
                self.max_requests
            ));
        }
        None
    }

    /// Why the hard limit is reached, if it is: the proxy refuses every
    /// request, interrupting running agents.
    pub fn hard_exhaustion(&self) -> Option<String> {
        let tokens = self.tokens.load(Ordering::Relaxed);
        let max_tokens = hard_limit(self.max_tokens);
        if tokens >= max_tokens {
            return Some(format!(
                "hard token limit reached ({tokens}/{max_tokens} tokens)"
            ));
        }
        let requests = self.requests.load(Ordering::Relaxed);
        let max_requests = hard_limit(self.max_requests);
        if requests >= max_requests {
            return Some(format!(
                "hard request limit reached ({requests}/{max_requests} requests)"
            ));
        }
        None
    }

    /// Everything used so far this run.
    pub fn tally(&self) -> Tally {
        *self.tally.lock().expect("tally lock")
    }

    /// Adds one response's usage, returning the run's token total.
    fn record(&self, response: &Tally) -> u64 {
        let mut tally = self.tally.lock().expect("tally lock");
        tally.calls += response.calls;
        tally.input += response.input;
        tally.cached += response.cached;
        tally.output += response.output;
        tally.cost += response.cost;
        let tokens = response.tokens();
        self.tokens.fetch_add(tokens, Ordering::Relaxed) + tokens
    }
}

/// LLM usage added up over some calls.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Tally {
    pub calls: u64,
    /// Input tokens not read from the provider's cache.
    pub input: u64,
    /// Input tokens read from the provider's cache.
    pub cached: u64,
    pub output: u64,
    /// List price in USD, as OpenCode reports it (`list_cost`). Other
    /// providers don't, leaving it at 0.
    pub cost: f64,
}

impl Tally {
    /// What was used after `earlier`, a tally of the same run.
    pub fn since(&self, earlier: &Tally) -> Tally {
        Tally {
            calls: self.calls - earlier.calls,
            input: self.input - earlier.input,
            cached: self.cached - earlier.cached,
            output: self.output - earlier.output,
            cost: self.cost - earlier.cost,
        }
    }

    /// What counts against the token budget: everything but cache reads.
    fn tokens(&self) -> u64 {
        self.input + self.output
    }
}

impl std::fmt::Display for Tally {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let all_input = self.input + self.cached;
        let hits = if all_input == 0 {
            0.0
        } else {
            self.cached as f64 * 100.0 / all_input as f64
        };
        write!(
            f,
            "{} call(s), {} input, {} output, {hits:.0}% cache hits, ${:.4}",
            self.calls, self.input, self.output, self.cost
        )
    }
}

pub struct Proxy {
    pub usage: Arc<Usage>,
    pub phantom_token: String,
    pub port: u16,
    server: Arc<tiny_http::Server>,
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.server.unblock();
    }
}

struct Upstream {
    base_url: String,
    api_key: String,
    protocol: LlmProtocol,
    /// Sent as `x-opencode-session`, which OpenCode Go rejects requests
    /// without. Other providers ignore it.
    session: String,
    agent: ureq::Agent,
}

impl Proxy {
    pub fn start(
        bind: SocketAddr,
        secrets: &LlmSecrets,
        protocol: LlmProtocol,
        budget: &Budget,
    ) -> Result<Proxy> {
        let server = Arc::new(
            tiny_http::Server::http(bind).map_err(|e| anyhow!("binding proxy to {bind}: {e}"))?,
        );
        let port = server
            .server_addr()
            .to_ip()
            .map_or(bind.port(), |a| a.port());
        let phantom_token = random_id("msd-phantom")?;
        let usage = Arc::new(Usage {
            tokens: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            max_tokens: budget.max_tokens,
            max_requests: budget.max_requests,
            tally: Mutex::default(),
        });
        let upstream = Arc::new(Upstream {
            base_url: secrets.base_url.trim_end_matches('/').to_owned(),
            api_key: secrets.api_key.clone(),
            protocol,
            session: random_id("msd-session")?,
            agent: ureq::Agent::config_builder()
                .http_status_as_error(false)
                .timeout_global(Some(Duration::from_secs(15 * 60)))
                .build()
                .into(),
        });

        let accept = Arc::clone(&server);
        let token = phantom_token.clone();
        let usage_for_server = Arc::clone(&usage);
        std::thread::spawn(move || {
            for request in accept.incoming_requests() {
                let upstream = Arc::clone(&upstream);
                let usage = Arc::clone(&usage_for_server);
                let token = token.clone();
                std::thread::spawn(move || handle(request, &upstream, &usage, &token));
            }
        });
        log::info!("LLM proxy listening on {bind}");
        Ok(Proxy {
            usage,
            phantom_token,
            port,
            server,
        })
    }
}

fn random_id(prefix: &str) -> Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("getting random bytes: {e}"))?;
    Ok(format!(
        "{prefix}-{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    ))
}

fn error_response(status: u16, message: &str) -> tiny_http::Response<std::io::Cursor<Vec<u8>>> {
    let body = serde_json::json!({"error": {"message": message, "type": "msd_proxy"}}).to_string();
    tiny_http::Response::from_string(body)
        .with_status_code(status)
        .with_header(
            tiny_http::Header::from_bytes("Content-Type", "application/json")
                .expect("valid header"),
        )
}

fn handle(mut request: tiny_http::Request, upstream: &Upstream, usage: &Arc<Usage>, token: &str) {
    let respond_error = |request: tiny_http::Request, status: u16, message: &str| {
        log::warn!("proxy: {status} {message}");
        let _ = request.respond(error_response(status, message));
    };

    let authorised = request.headers().iter().any(|h| {
        let value = h.value.as_str();
        (h.field.equiv("authorization") && value.strip_prefix("Bearer ") == Some(token))
            || (h.field.equiv("x-api-key") && value == token)
    });
    if !authorised {
        return respond_error(request, 401, "not authorised");
    }
    let path = request.url().split('?').next().unwrap_or("").to_owned();
    if !ALLOWED_PATHS.contains(&path.as_str()) {
        return respond_error(request, 403, &format!("path {path} is not allowed"));
    }
    // 402 rather than 429: agents retry 429s forever.
    if let Some(reason) = usage.hard_exhaustion() {
        return respond_error(request, 402, &format!("this run's LLM {reason}"));
    }
    usage.requests.fetch_add(1, Ordering::Relaxed);

    let mut body = Vec::new();
    if request
        .as_reader()
        .take(MAX_REQUEST_BYTES)
        .read_to_end(&mut body)
        .is_err()
    {
        return respond_error(request, 400, "could not read request body");
    }

    let url = format!("{}{path}", upstream.base_url);
    let method = request.method().as_str().to_owned();
    let mut outbound = ureq::http::Request::builder()
        .method(method.as_str())
        .uri(&url);
    for header in request.headers() {
        let name = header.field.as_str().as_str().to_ascii_lowercase();
        if FORWARDED_HEADERS.contains(&name.as_str()) {
            outbound = outbound.header(name, header.value.as_str());
        }
    }
    outbound = outbound
        .header("accept-encoding", "identity")
        .header("x-opencode-session", &upstream.session);
    outbound = match upstream.protocol {
        LlmProtocol::Openai => {
            outbound.header("authorization", format!("Bearer {}", upstream.api_key))
        }
        LlmProtocol::Anthropic => outbound.header("x-api-key", &upstream.api_key),
    };
    let outbound = match outbound.body(body) {
        Ok(outbound) => outbound,
        Err(e) => return respond_error(request, 400, &format!("bad request: {e}")),
    };
    let response = match upstream.agent.run(outbound) {
        Ok(response) => response,
        Err(e) => return respond_error(request, 502, &format!("upstream: {e}")),
    };

    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json")
        .to_owned();
    let mut reader = UsageTap::new(
        response.into_body().into_reader(),
        Arc::clone(usage),
        upstream.protocol,
        !content_type.contains("event-stream"),
    );
    reader.label = format!("{method} {path} -> {status}");
    let headers = vec![
        tiny_http::Header::from_bytes("Content-Type", content_type.as_bytes())
            .expect("valid header"),
    ];
    let _ = request.respond(tiny_http::Response::new(
        status.into(),
        headers,
        reader,
        None,
        None,
    ));
}

/// Passes a response through while picking token usage out of it, adding it
/// to the run's total when the response ends.
struct UsageTap<R> {
    inner: R,
    usage: Arc<Usage>,
    protocol: LlmProtocol,
    /// Names the call in the log line written when it ends.
    label: String,
    /// A plain JSON body is parsed whole; an event stream line by line.
    whole: bool,
    buffer: Vec<u8>,
    counts: TokenCounts,
}

#[derive(Debug, Default, PartialEq)]
struct TokenCounts {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    cost: f64,
}

impl TokenCounts {
    /// Usage objects repeat (and grow) across stream events, so keep the
    /// largest of each.
    fn observe(&mut self, value: &Value) {
        match value {
            Value::Object(object) => {
                for (key, v) in object {
                    let n = v.as_u64();
                    match (key.as_str(), n) {
                        ("prompt_tokens" | "input_tokens", Some(n)) => {
                            self.input = self.input.max(n)
                        }
                        ("completion_tokens" | "output_tokens", Some(n)) => {
                            self.output = self.output.max(n)
                        }
                        ("cached_tokens" | "cache_read_input_tokens", Some(n)) => {
                            self.cache_read = self.cache_read.max(n)
                        }
                        ("cache_creation_input_tokens", Some(n)) => {
                            self.cache_write = self.cache_write.max(n)
                        }
                        ("list_cost", _) => self.cost = self.cost.max(v.as_f64().unwrap_or(0.0)),
                        _ => self.observe(v),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|v| self.observe(v)),
            _ => {}
        }
    }

    fn tally(&self, protocol: LlmProtocol) -> Tally {
        let input = match protocol {
            // OpenAI counts cache reads as part of the prompt, Anthropic
            // apart from it, cache writes included.
            LlmProtocol::Openai => self.input.saturating_sub(self.cache_read),
            LlmProtocol::Anthropic => self.input + self.cache_write,
        };
        Tally {
            calls: 1,
            input,
            cached: self.cache_read,
            output: self.output,
            cost: self.cost,
        }
    }
}

impl<R> UsageTap<R> {
    fn new(inner: R, usage: Arc<Usage>, protocol: LlmProtocol, whole: bool) -> Self {
        UsageTap {
            inner,
            usage,
            protocol,
            label: String::new(),
            whole,
            buffer: Vec::new(),
            counts: TokenCounts::default(),
        }
    }

    fn scan_lines(&mut self) {
        while let Some(newline) = self.buffer.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=newline).collect();
            let line = String::from_utf8_lossy(&line);
            let data = line.trim().trim_start_matches("data:").trim();
            if data.contains("tokens")
                && let Ok(value) = serde_json::from_str::<Value>(data)
            {
                self.counts.observe(&value);
            }
        }
    }
}

impl<R: Read> Read for UsageTap<R> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(out)?;
        if self.buffer.len() < 16 * 1024 * 1024 {
            self.buffer.extend_from_slice(&out[..n]);
        }
        if !self.whole {
            self.scan_lines();
        }
        Ok(n)
    }
}

impl<R> Drop for UsageTap<R> {
    fn drop(&mut self) {
        if self.whole {
            if let Ok(value) = serde_json::from_slice::<Value>(&self.buffer) {
                self.counts.observe(&value);
            }
        } else {
            self.buffer.push(b'\n');
            self.scan_lines();
        }
        let tally = self.counts.tally(self.protocol);
        let run_tokens = self.usage.record(&tally);
        log::debug!(
            "proxy: {}: {} tokens ({run_tokens} this run)",
            self.label,
            tally.tokens()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage() -> Arc<Usage> {
        Arc::new(Usage {
            tokens: AtomicU64::new(0),
            requests: AtomicU64::new(0),
            max_tokens: 100,
            max_requests: 10,
            tally: Mutex::default(),
        })
    }

    #[test]
    fn counts_anthropic_stream_usage() {
        let stream = "event: message_start\n\
            data: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":30,\"output_tokens\":1}}}\n\n\
            event: message_delta\n\
            data: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":12}}\n\n";
        let usage = usage();
        let mut tap = UsageTap::new(
            stream.as_bytes(),
            Arc::clone(&usage),
            LlmProtocol::Anthropic,
            false,
        );
        let mut out = String::new();
        tap.read_to_string(&mut out).unwrap();
        drop(tap);
        assert_eq!(out, stream);
        assert_eq!(usage.tokens.load(Ordering::Relaxed), 42);
    }

    #[test]
    fn counts_openai_json_usage() {
        let body =
            "{\n  \"usage\": {\n    \"prompt_tokens\": 90,\n    \"completion_tokens\": 20\n  }\n}";
        let usage = usage();
        let mut tap = UsageTap::new(
            body.as_bytes(),
            Arc::clone(&usage),
            LlmProtocol::Openai,
            true,
        );
        std::io::copy(&mut tap, &mut std::io::sink()).unwrap();
        drop(tap);
        assert_eq!(usage.tokens.load(Ordering::Relaxed), 110);
        assert!(usage.exhaustion().is_some());
    }

    #[test]
    fn explains_why_the_budget_is_spent() {
        let usage = usage();
        assert_eq!(usage.exhaustion(), None);
        usage.requests.store(10, Ordering::Relaxed);
        assert_eq!(
            usage.exhaustion().as_deref(),
            Some("request budget spent (10/10 requests)")
        );
        usage.requests.store(0, Ordering::Relaxed);
        usage.tokens.store(123, Ordering::Relaxed);
        assert_eq!(
            usage.exhaustion().as_deref(),
            Some("token budget spent (123/100 tokens)")
        );
    }

    #[test]
    fn lets_running_agents_go_past_the_soft_limit() {
        let usage = usage();
        usage.requests.store(10, Ordering::Relaxed);
        assert!(usage.exhaustion().is_some());
        assert_eq!(usage.hard_exhaustion(), None);
        usage.requests.store(12, Ordering::Relaxed);
        assert_eq!(
            usage.hard_exhaustion().as_deref(),
            Some("hard request limit reached (12/12 requests)")
        );
        usage.requests.store(0, Ordering::Relaxed);
        usage.tokens.store(119, Ordering::Relaxed);
        assert_eq!(usage.hard_exhaustion(), None);
        usage.tokens.store(120, Ordering::Relaxed);
        assert_eq!(
            usage.hard_exhaustion().as_deref(),
            Some("hard token limit reached (120/120 tokens)")
        );
    }

    #[test]
    fn tallies_opencode_go_cache_hits_and_cost() {
        let stream = "data: {\"choices\":[{\"delta\":{\"content\":\"Hi!\"}}]}\n\n\
            data: {\"choices\":[],\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":50,\
            \"total_tokens\":1050,\"prompt_tokens_details\":{\"cached_tokens\":800},\
            \"completion_tokens_details\":{\"reasoning_tokens\":20},\"cost\":0,\
            \"opencode\":{\"billing_source\":\"go\",\"list_cost\":0.0025,\"allowance\":0.0015,\
            \"tokens\":{\"input\":200,\"output\":50,\"reasoning\":20,\"cache_read\":800}}}}\n\n\
            data: [DONE]\n\n";
        let usage = usage();
        let tap = UsageTap::new(
            stream.as_bytes(),
            Arc::clone(&usage),
            LlmProtocol::Openai,
            false,
        );
        std::io::copy(&mut { tap }, &mut std::io::sink()).unwrap();
        assert_eq!(
            usage.tally(),
            Tally {
                calls: 1,
                input: 200,
                cached: 800,
                output: 50,
                cost: 0.0025,
            }
        );
        assert_eq!(usage.tokens.load(Ordering::Relaxed), 250);
    }

    #[test]
    fn tallies_anthropic_cache_reads_and_writes() {
        let body = "{\"usage\":{\"input_tokens\":10,\"cache_read_input_tokens\":100,\
            \"cache_creation_input_tokens\":50,\"output_tokens\":5}}";
        let usage = usage();
        let tap = UsageTap::new(
            body.as_bytes(),
            Arc::clone(&usage),
            LlmProtocol::Anthropic,
            true,
        );
        std::io::copy(&mut { tap }, &mut std::io::sink()).unwrap();
        let tally = usage.tally();
        assert_eq!((tally.input, tally.cached, tally.output), (60, 100, 5));
        assert_eq!(usage.tokens.load(Ordering::Relaxed), 65);
    }

    #[test]
    fn rounds_up_a_tally() {
        let before = Tally {
            calls: 2,
            input: 100,
            cached: 0,
            output: 10,
            cost: 0.001,
        };
        let after = Tally {
            calls: 5,
            input: 300,
            cached: 800,
            output: 60,
            cost: 0.0133,
        };
        assert_eq!(
            after.since(&before).to_string(),
            "3 call(s), 200 input, 50 output, 80% cache hits, $0.0123"
        );
        assert_eq!(
            Tally::default().to_string(),
            "0 call(s), 0 input, 0 output, 0% cache hits, $0.0000"
        );
    }

    #[test]
    fn rejects_without_the_phantom_token_and_enforces_paths() {
        let secrets = LlmSecrets {
            base_url: "http://127.0.0.1:9".into(),
            api_key: "real-key".into(),
            model: "m".into(),
        };
        let budget = Budget {
            max_jobs: 1,
            parallel_jobs: 1,
            max_wall_minutes: 1,
            max_tokens: 10,
            max_requests: 10,
            max_failures: 1,
            max_spec_reviews: 1,
            max_spec_audits: 1,
            ticket_correlations: 1,
        };
        let proxy = Proxy::start(
            "127.0.0.1:0".parse().unwrap(),
            &secrets,
            LlmProtocol::Openai,
            &budget,
        )
        .unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let url = |path: &str| format!("http://127.0.0.1:{}{path}", proxy.port);
        let status =
            |r: Result<ureq::http::Response<ureq::Body>, ureq::Error>| r.unwrap().status().as_u16();

        assert_eq!(
            status(agent.post(&url("/chat/completions")).send("{}")),
            401
        );
        assert_eq!(
            status(
                agent
                    .post(&url("/chat/completions"))
                    .header("Authorization", "Bearer real-key")
                    .send("{}")
            ),
            401
        );
        let bearer = format!("Bearer {}", proxy.phantom_token);
        assert_eq!(
            status(
                agent
                    .get(&url("/admin"))
                    .header("Authorization", &bearer)
                    .call()
            ),
            403
        );
        // Allowed, but the upstream is unreachable.
        assert_eq!(
            status(
                agent
                    .post(&url("/chat/completions"))
                    .header("Authorization", &bearer)
                    .send("{}")
            ),
            502
        );
        // Past the budget, running agents may still finish...
        proxy.usage.tokens.store(10, Ordering::Relaxed);
        assert_eq!(
            status(
                agent
                    .post(&url("/chat/completions"))
                    .header("Authorization", &bearer)
                    .send("{}")
            ),
            502
        );
        // ...up to the hard limit.
        proxy.usage.tokens.store(12, Ordering::Relaxed);
        assert_eq!(
            status(
                agent
                    .post(&url("/chat/completions"))
                    .header("Authorization", &bearer)
                    .send("{}")
            ),
            402
        );
    }

    #[test]
    fn sends_one_opencode_session_per_run() {
        let upstream = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let upstream_port = upstream.server_addr().to_ip().unwrap().port();
        let seen = std::thread::spawn(move || {
            (0..2)
                .map(|_| {
                    let request = upstream.recv().unwrap();
                    let sessions: Vec<String> = request
                        .headers()
                        .iter()
                        .filter(|h| h.field.equiv("x-opencode-session"))
                        .map(|h| h.value.as_str().to_owned())
                        .collect();
                    let _ = request.respond(tiny_http::Response::from_string("{}"));
                    sessions
                })
                .collect::<Vec<_>>()
        });

        let secrets = LlmSecrets {
            base_url: format!("http://127.0.0.1:{upstream_port}"),
            api_key: "real-key".into(),
            model: "m".into(),
        };
        let budget = Budget {
            max_jobs: 1,
            parallel_jobs: 1,
            max_wall_minutes: 1,
            max_tokens: 10,
            max_requests: 10,
            max_failures: 1,
            max_spec_reviews: 1,
            max_spec_audits: 1,
            ticket_correlations: 1,
        };
        let proxy = Proxy::start(
            "127.0.0.1:0".parse().unwrap(),
            &secrets,
            LlmProtocol::Openai,
            &budget,
        )
        .unwrap();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let url = format!("http://127.0.0.1:{}/chat/completions", proxy.port);
        let bearer = format!("Bearer {}", proxy.phantom_token);
        for session in [None, Some("chosen-by-the-agent")] {
            let mut request = agent.post(&url).header("Authorization", &bearer);
            if let Some(session) = session {
                request = request.header("x-opencode-session", session);
            }
            assert_eq!(request.send("{}").unwrap().status().as_u16(), 200);
        }

        let seen = seen.join().unwrap();
        assert_eq!(seen[0].len(), 1);
        assert_ne!(seen[0][0], "chosen-by-the-agent");
        assert_eq!(seen[1], seen[0]);
    }
}
