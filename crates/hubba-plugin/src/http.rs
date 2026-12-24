//! Network requests (HTTP and HTTPS) to the hosts named in [`crate::Info::net`].
//!
//! The user allows each host once. Until then (or if they say no) a request ends with an
//! error whose [`HttpError::permission`] says so; show that on your page.
//!
//! For a server of the user's own, or one that wants a key, declare a [`crate::Login`] and use
//! `login:<key>/<path>` as the address.
//!
//! Requests never block hubba's window. Start one, keep the [`Request`], and look for the
//! answer with [`Request::poll`] in `refresh` or `ui` (hubba redraws when it arrives):
//!
//! ```ignore
//! // in refresh(), when there is no request running and the data is old:
//! self.loading = Some(http::get("https://api.open-meteo.com/v1/forecast?latitude=59.3&longitude=18.1&current=temperature_2m"));
//! // in ui() or refresh():
//! if let Some(done) = self.loading.as_ref().and_then(|r| r.poll()) {
//!     self.loading = None;
//!     match done {
//!         Ok(res) => self.weather = res.json().ok(),
//!         Err(e) => self.error = Some(e.message),
//!     }
//! }
//! ```
//!
//! In a tool call you may simply wait: `let res = http::get(url).wait()?;` (outside the
//! window, e.g. when an AI calls the tool through `hubba mcp`; in the window `wait` gives
//! up at once rather than freeze it).

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde_json::{json, Value};

use crate::sys;

/// A running request. Dropping it is fine: the answer is then thrown away.
#[derive(Debug)]
pub struct Request {
    handle: i64,
}

/// A finished request.
#[derive(Clone, Debug, Default)]
pub struct Response {
    /// HTTP status, e.g. 200. A 404 or 500 is still a `Response`: check it.
    pub status: u16,
    /// Header names in lowercase.
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

impl Response {
    /// `true` for 2xx statuses.
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// The body as JSON.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, String> {
        serde_json::from_str(&self.body)
            .map_err(|e| format!("the answer is not the expected JSON: {e}"))
    }
}

/// Why a request failed.
#[derive(Clone, Debug, Default)]
pub struct HttpError {
    /// Plain text, fine to show to the user or an AI.
    pub message: String,
    /// `Some("ask")`: waiting for the user to allow the host or log in. `Some("refused")`: they
    /// said no. `None`: a network problem (no connection, timeout, bad address…).
    pub permission: Option<String>,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<HttpError> for String {
    fn from(e: HttpError) -> String {
        e.message
    }
}

impl Request {
    /// The answer, once it has arrived. Returns `Some` only once.
    pub fn poll(&self) -> Option<Result<Response, HttpError>> {
        sys::http_poll(self.handle).map(|bytes| parse(&bytes))
    }

    /// Wait for the answer (at most 30 s). Use it in tool calls, not in `ui`.
    pub fn wait(self) -> Result<Response, HttpError> {
        match sys::http_wait(self.handle, 30_000) {
            Some(bytes) => parse(&bytes),
            None => Err(HttpError {
                message: "no answer yet (requests can't be waited for in the window)".into(),
                permission: None,
            }),
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Response, HttpError> {
    let v: Value = serde_json::from_slice(bytes).unwrap_or_default();
    if let Some(e) = failed(&v) {
        return Err(e);
    }
    Ok(Response {
        status: v["status"]
            .as_u64()
            .and_then(|s| u16::try_from(s).ok())
            .unwrap_or(0),
        headers: serde_json::from_value(v["headers"].clone()).unwrap_or_default(),
        body: v["body"].as_str().unwrap_or_default().to_owned(),
    })
}

/// `{"error": "…", "permission": "…"}` from hubba.
pub(crate) fn failed(v: &Value) -> Option<HttpError> {
    let text = |key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(HttpError {
        message: text("error")?,
        permission: text("permission"),
    })
}

/// Start a request with any method (`GET`, `POST`, `PUT`, `PATCH`, `DELETE`, `HEAD`),
/// headers and an optional text body.
pub fn request(method: &str, url: &str, headers: &[(&str, &str)], body: Option<&str>) -> Request {
    let headers: BTreeMap<&str, &str> = headers.iter().copied().collect();
    let json = json!({"method": method, "url": url, "headers": headers, "body": body});
    Request {
        handle: sys::http_request(&serde_json::to_vec(&json).unwrap_or_default()),
    }
}

/// Start a GET request.
pub fn get(url: &str) -> Request {
    request("GET", url, &[], None)
}

/// Start a GET request with headers, e.g. `&[("Authorization", "Bearer …")]`.
pub fn get_with(url: &str, headers: &[(&str, &str)]) -> Request {
    request("GET", url, headers, None)
}

/// Start a POST request with a JSON body (and `Content-Type: application/json`).
pub fn post_json(url: &str, headers: &[(&str, &str)], body: &Value) -> Request {
    let mut all = vec![("Content-Type", "application/json")];
    all.extend_from_slice(headers);
    request("POST", url, &all, Some(&body.to_string()))
}
