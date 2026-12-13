//! The blocking HTTP client every cloud backend uses.
//!
//! On top of `ureq` this adds what a cloud client actually needs: retries with
//! exponential backoff honouring `Retry-After`, ranged GETs, streaming request
//! and response bodies, and a per-host circuit breaker so one dead provider
//! cannot stall the UI.

use omni_core::{Error, Result};
use std::collections::HashMap;
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Retry policy derived from a status code and any `Retry-After` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Fail immediately: the request is wrong, not the network.
    Fail,
    /// Try again after the given delay.
    Retry(Duration),
    /// Succeeded.
    Ok,
}

/// Exponential backoff with a cap, in milliseconds, for attempt `n` (0-based).
pub fn backoff_ms(attempt: u32, base_ms: u64, cap_ms: u64) -> u64 {
    let exp = base_ms.saturating_mul(1u64 << attempt.min(16));
    let capped = exp.min(cap_ms);
    // Jitter spreads retries from parallel workers. Deterministic here so tests
    // are reproducible: the caller adds jitter when it wants it.
    capped
}

/// What to do about this response.
pub fn decide(status: u16, retry_after: Option<&str>, attempt: u32, max_retries: u32) -> Decision {
    if (200..300).contains(&status) {
        return Decision::Ok;
    }
    if status == 429 || (500..600).contains(&status) || status == 408 {
        if attempt >= max_retries {
            return Decision::Fail;
        }
        let wait = retry_after
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|secs| Duration::from_secs(secs.min(60)))
            .unwrap_or_else(|| Duration::from_millis(backoff_ms(attempt, 400, 8_000)));
        return Decision::Retry(wait);
    }
    Decision::Fail
}

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub max_retries: u32,
    pub timeout: Duration,
    pub user_agent: String,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            max_retries: 3,
            timeout: Duration::from_secs(60),
            user_agent: omni_core::USER_AGENT.to_string(),
        }
    }
}

/// A request about to be sent.
#[derive(Debug, Clone, Default)]
pub struct Request {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// Byte range for a ranged GET ("bytes=0-1023").
    pub range: Option<String>,
}

impl Request {
    pub fn new(method: &str, url: impl Into<String>) -> Self {
        Self {
            method: method.to_ascii_uppercase(),
            url: url.into(),
            ..Default::default()
        }
    }

    pub fn get(url: impl Into<String>) -> Self {
        Self::new("GET", url)
    }
    pub fn head(url: impl Into<String>) -> Self {
        Self::new("HEAD", url)
    }
    pub fn put(url: impl Into<String>) -> Self {
        Self::new("PUT", url)
    }
    pub fn post(url: impl Into<String>) -> Self {
        Self::new("POST", url)
    }
    pub fn delete(url: impl Into<String>) -> Self {
        Self::new("DELETE", url)
    }

    pub fn header(mut self, k: &str, v: impl Into<String>) -> Self {
        self.headers.push((k.to_string(), v.into()));
        self
    }

    pub fn body(mut self, b: impl Into<Vec<u8>>) -> Self {
        self.body = Some(b.into());
        self
    }

    pub fn range(mut self, from: u64, to: Option<u64>) -> Self {
        self.range = Some(match to {
            Some(t) => format!("bytes={from}-{t}"),
            None => format!("bytes={from}-"),
        });
        self
    }
}

/// A response with its body already read into memory (metadata calls are small).
#[derive(Debug)]
pub struct Response {
    pub status: u16,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    pub elapsed: Duration,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_ascii_lowercase()).map(|s| s.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    pub fn json(&self) -> Result<serde_json::Value> {
        serde_json::from_slice(&self.body).map_err(|e| {
            Error::Corrupt(format!(
                "bad JSON from server: {e} (body starts: {})",
                self.text().chars().take(200).collect::<String>()
            ))
        })
    }

    pub fn ok(self) -> Result<Self> {
        if (200..300).contains(&self.status) {
            Ok(self)
        } else {
            Err(Error::Http {
                kind: self.text().chars().take(400).collect::<String>(),
                status: self.status,
                url: String::new(),
            })
        }
    }
}

/// Cheap circuit breaker: after `threshold` consecutive failures a host is
/// considered down for `cooldown`, so the UI fails fast instead of hanging.
#[derive(Debug, Default)]
struct HostHealth {
    failures: u32,
    opened_at: Option<Instant>,
}

/// The client. Cheap to clone and safe to share across worker threads.
#[derive(Clone)]
pub struct Client {
    agent: Arc<ureq::Agent>,
    pub cfg: HttpConfig,
    health: Arc<parking_lot::Mutex<HashMap<String, HostHealth>>>,
    open_threshold: u32,
    cooldown: Duration,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("cfg", &self.cfg).finish()
    }
}

impl Default for Client {
    fn default() -> Self {
        Self::new(HttpConfig::default())
    }
}

impl Client {
    pub fn new(cfg: HttpConfig) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(cfg.timeout)
            .user_agent(&cfg.user_agent)
            .build();
        Self {
            agent: Arc::new(agent),
            cfg,
            health: Default::default(),
            open_threshold: 4,
            cooldown: Duration::from_secs(20),
        }
    }

    /// Run a request, retrying recoverable failures.
    pub fn send(&self, req: &Request) -> Result<Response> {
        let host = host_of(&req.url);
        self.check_circuit(&host)?;

        let mut attempt = 0u32;
        loop {
            let started = Instant::now();
            let outcome = self.once(req);
            match outcome {
                Ok(resp) => {
                    match decide(
                        resp.status,
                        resp.header("retry-after"),
                        attempt,
                        self.cfg.max_retries,
                    ) {
                        Decision::Ok => {
                            self.record_success(&host);
                            return Ok(resp);
                        }
                        Decision::Retry(wait) => {
                            attempt += 1;
                            std::thread::sleep(wait);
                            continue;
                        }
                        Decision::Fail => {
                            self.record_failure(&host);
                            return Err(Error::Http {
                                kind: resp.text().chars().take(300).collect(),
                                status: resp.status,
                                url: req.url.clone(),
                            });
                        }
                    }
                }
                Err(e) => {
                    if attempt >= self.cfg.max_retries || !e.retryable() {
                        self.record_failure(&host);
                        return Err(e);
                    }
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(backoff_ms(attempt, 400, 8_000)));
                    let _ = started;
                }
            }
        }
    }

    fn once(&self, req: &Request) -> Result<Response> {
        let mut r = match req.method.as_str() {
            "GET" => self.agent.get(&req.url),
            "HEAD" => self.agent.head(&req.url),
            "PUT" => self.agent.put(&req.url),
            "POST" => self.agent.post(&req.url),
            "DELETE" => self.agent.delete(&req.url),
            "PATCH" => self.agent.request("PATCH", &req.url),
            "OPTIONS" => self.agent.request("OPTIONS", &req.url),
            "PROPFIND" | "MKCOL" | "MOVE" | "COPY" | "LOCK" | "UNLOCK" => {
                self.agent.request(&req.method, &req.url)
            }
            other => return Err(Error::Invalid(format!("unsupported method {other}"))),
        };
        for (k, v) in &req.headers {
            r = r.set(k, v);
        }
        if let Some(range) = &req.range {
            r = r.set("Range", range);
        }

        let started = Instant::now();
        // ureq treats non-2xx as an error; we want the response so we can decide.
        let resp = match &req.body {
            Some(b) => r.send_bytes(b),
            None => r.call(),
        };
        let resp = match resp {
            Ok(x) => x,
            Err(ureq::Error::Status(_, x)) => x,
            Err(ureq::Error::Transport(t)) => {
                return Err(Error::Network(format!("{}: {t}", req.url)));
            }
        };

        let status = resp.status();
        let mut headers = HashMap::new();
        for name in resp.headers_names() {
            if let Some(v) = resp.header(&name) {
                headers.insert(name.to_ascii_lowercase(), v.to_string());
            }
        }
        let mut body = Vec::new();
        // A HEAD response has no body; read_to_end handles that.
        let mut reader = resp.into_reader();
        let _ = reader.read_to_end(&mut body);
        Ok(Response {
            status,
            headers,
            body,
            elapsed: started.elapsed(),
        })
    }

    /// GET a URL and stream the body, for large files. Not retried: the caller
    /// owns resume logic and knows the byte offset.
    pub fn get_stream(&self, url: &str, headers: &[(String, String)], range: Option<String>)
        -> Result<Box<dyn Read + Send>> {
        let mut r = self.agent.get(url);
        for (k, v) in headers {
            r = r.set(k, v);
        }
        if let Some(rg) = range {
            r = r.set("Range", &rg);
        }
        let resp = match r.call() {
            Ok(x) => x,
            Err(ureq::Error::Status(s, _)) => {
                return Err(Error::http(s, url));
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(Error::Network(format!("{url}: {t}")));
            }
        };
        Ok(Box::new(resp.into_reader()))
    }

    fn check_circuit(&self, host: &str) -> Result<()> {
        let h = self.health.lock();
        if let Some(hh) = h.get(host) {
            if let Some(opened) = hh.opened_at {
                if opened.elapsed() < self.cooldown {
                    return Err(Error::Network(format!(
                        "{host} is unreachable ({} failed attempts, retrying in {}s)",
                        hh.failures,
                        (self.cooldown - opened.elapsed()).as_secs()
                    )));
                }
            }
        }
        Ok(())
    }

    fn record_success(&self, host: &str) {
        self.health.lock().remove(host);
    }

    fn record_failure(&self, host: &str) {
        let mut h = self.health.lock();
        let e = h.entry(host.to_string()).or_default();
        e.failures += 1;
        if e.failures >= self.open_threshold {
            e.opened_at = Some(Instant::now());
        }
    }

    /// Force the breaker closed (used after the user edits a backend).
    pub fn reset(&self, host: &str) {
        self.health.lock().remove(host);
    }
}

/// Scheme + authority of a URL, for grouping failures.
pub fn host_of(url: &str) -> String {
    let after = url.split("://").nth(1).unwrap_or(url);
    after.split('/').next().unwrap_or(after).to_string()
}

/// Join a base URL and a path without doubling or dropping slashes.
pub fn join_url(base: &str, path: &str) -> String {
    let b = base.trim_end_matches('/');
    let p = path.trim_start_matches('/');
    if p.is_empty() {
        b.to_string()
    } else {
        format!("{b}/{p}")
    }
}

/// Percent-encode one path segment.
pub fn encode(seg: &str) -> String {
    omni_core::hash::encode_path(seg, false)
}

/// Percent-encode a path, keeping the slashes.
pub fn encode_path(path: &str) -> String {
    omni_core::hash::encode_path(path.trim_start_matches('/'), true)
}

/// Basic auth header value.
pub fn basic_auth(user: &str, pass: &str) -> String {
    use base64::Engine;
    let raw = format!("{user}:{pass}");
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(raw))
}

/// Bearer auth header value.
pub fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_then_caps() {
        assert_eq!(backoff_ms(0, 400, 8000), 400);
        assert_eq!(backoff_ms(1, 400, 8000), 800);
        assert_eq!(backoff_ms(2, 400, 8000), 1600);
        assert_eq!(backoff_ms(10, 400, 8000), 8000);
    }

    #[test]
    fn retry_decisions() {
        assert_eq!(decide(200, None, 0, 3), Decision::Ok);
        assert_eq!(decide(404, None, 0, 3), Decision::Fail);
        assert_eq!(decide(401, None, 0, 3), Decision::Fail);
        assert!(matches!(decide(503, None, 0, 3), Decision::Retry(_)));
        assert!(matches!(decide(429, None, 0, 3), Decision::Retry(_)));
        // retry-after wins when it is parseable
        match decide(429, Some("7"), 0, 3) {
            Decision::Retry(d) => assert_eq!(d, Duration::from_secs(7)),
            other => panic!("{other:?}"),
        }
        // exhausted
        assert_eq!(decide(503, None, 3, 3), Decision::Fail);
    }

    #[test]
    fn url_join_and_host() {
        assert_eq!(join_url("https://a/b", "/c"), "https://a/b/c");
        assert_eq!(join_url("https://a/b/", "c"), "https://a/b/c");
        assert_eq!(join_url("https://a/b", ""), "https://a/b");
        assert_eq!(host_of("https://api.example.com/v1/x"), "api.example.com");
        assert_eq!(host_of("nonsense"), "nonsense");
    }

    #[test]
    fn encoding_is_safe() {
        assert_eq!(encode("a b"), "a%20b");
        assert_eq!(encode_path("/a b/c"), "a%20b/c");
    }

    #[test]
    fn auth_headers() {
        assert_eq!(basic_auth("u", "p"), "Basic dTpw");
        assert_eq!(bearer("tok"), "Bearer tok");
    }

    #[test]
    fn circuit_opens_after_repeated_failure() {
        let c = Client::new(HttpConfig {
            max_retries: 0,
            timeout: Duration::from_millis(50),
            user_agent: "t".into(),
        });
        // Nothing is listening on port 1, so these fail fast.
        for _ in 0..4 {
            let _ = c.send(&Request::get("http://127.0.0.1:1/x"));
        }
        let err = c.send(&Request::get("http://127.0.0.1:1/x")).unwrap_err();
        assert!(
            err.to_string().contains("unreachable"),
            "circuit should be open, got: {err}"
        );
        c.reset("127.0.0.1:1");
        assert!(!c.send(&Request::get("http://127.0.0.1:1/x"))
            .unwrap_err()
            .to_string()
            .contains("unreachable"));
    }
}
