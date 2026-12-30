use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::watch;

use crate::engine::domain::models::ExchangeName;

use super::error::ExchangeError;

const CAP: usize = 200;

#[derive(Clone, Copy)]
pub enum Call {
    OrderBook,
    Wallet,
    Order,
    Status,
    Cancel,
    Auth,
    Markets,
    Stats,
}

impl Call {
    fn name(self) -> &'static str {
        match self {
            Self::OrderBook => "orderbook",
            Self::Wallet => "wallet",
            Self::Order => "order",
            Self::Status => "status",
            Self::Cancel => "cancel",
            Self::Auth => "auth",
            Self::Markets => "markets",
            Self::Stats => "stats",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogRow {
    pub time: String,
    pub kind: String,
    pub exchange: String,
    pub endpoint: String,
    pub status: String,
    pub duration: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogBoard {
    pub rows: Vec<LogRow>,
}

struct Hub {
    rows: Mutex<VecDeque<LogRow>>,
    tx: watch::Sender<LogBoard>,
}

fn hub() -> &'static Hub {
    static HUB: OnceLock<Hub> = OnceLock::new();
    HUB.get_or_init(|| {
        let (tx, _) = watch::channel(LogBoard::default());
        Hub {
            rows: Mutex::new(VecDeque::new()),
            tx,
        }
    })
}

pub fn subscribe() -> watch::Receiver<LogBoard> {
    hub().tx.subscribe()
}

pub fn clear() {
    let hub = hub();
    hub.rows.lock().expect("request log").clear();
    publish(hub);
}

pub fn reason(venue: ExchangeName, text: impl Into<String>) {
    push(LogRow {
        time: clock(),
        kind: "reason".into(),
        exchange: format!("{venue:?}"),
        endpoint: String::new(),
        status: String::new(),
        duration: String::new(),
        detail: redact(&text.into()),
    });
}

pub(super) fn socket_error(venue: ExchangeName, detail: &str) {
    push(LogRow {
        time: clock(),
        kind: "ws".into(),
        exchange: format!("{venue:?}"),
        endpoint: "orderbook".into(),
        status: "reconnecting".into(),
        duration: String::new(),
        detail: redact(detail),
    });
}

pub fn http_error(venue: ExchangeName, call: Call, status: u16, detail: &str) {
    push(LogRow {
        time: clock(),
        kind: "http".into(),
        exchange: format!("{venue:?}"),
        endpoint: format!("{}/{:?}", call.name(), venue),
        status: status.to_string(),
        duration: String::new(),
        detail: redact(detail),
    });
}

#[cfg(test)]
tokio::task_local! {
    pub(super) static MOCK: Box<dyn Fn(reqwest::Request) -> Value>;
}

pub async fn send(
    venue: ExchangeName,
    call: Call,
    request: reqwest::RequestBuilder,
) -> Result<Fetched, ExchangeError> {
    let started = Instant::now();
    #[cfg(test)]
    if MOCK.try_with(|_| ()).is_ok() {
        let request = request.build()?;
        return Ok(Fetched {
            status: 200,
            body: MOCK.with(|respond| respond(request)).to_string(),
            started,
        });
    }
    match request.send().await {
        Err(err) => {
            push(http_row(venue, call, None, started.elapsed(), &err.to_string()));
            Err(err.into())
        }
        Ok(response) => finish(venue, call, started, response).await,
    }
}

pub fn decode_json<T: DeserializeOwned>(
    venue: ExchangeName,
    call: Call,
    fetched: &Fetched,
) -> Result<T, ExchangeError> {
    serde_json::from_str(&fetched.body).map_err(|_| {
        let detail = detail_from_body(fetched.status, &fetched.body);
        http_error(venue, call, fetched.status, &detail);
        ExchangeError::Api(detail)
    })
}

pub fn detail_from_body(status: u16, body: &str) -> String {
    venue_message(status, body)
}

pub fn detail_from_value(value: &Value) -> Option<String> {
    collect_detail(value).map(|text| redact(&text))
}

/// Bitpin wallet reads treat 401 as a retry, not a hard failure.
pub async fn send_keep_unauthorized(
    venue: ExchangeName,
    call: Call,
    request: reqwest::RequestBuilder,
) -> Result<Fetched, ExchangeError> {
    let started = Instant::now();
    match request.send().await {
        Err(err) => {
            push(http_row(venue, call, None, started.elapsed(), &err.to_string()));
            Err(err.into())
        }
        Ok(response) if response.status() == reqwest::StatusCode::UNAUTHORIZED => {
            let body = response.text().await.unwrap_or_default();
            let detail = detail_from_body(401, &body);
            push(http_row(
                venue,
                call,
                Some(401),
                started.elapsed(),
                &detail,
            ));
            Ok(Fetched {
                status: 401,
                body,
                started,
            })
        }
        Ok(response) => finish(venue, call, started, response).await,
    }
}

pub struct Fetched {
    pub status: u16,
    pub body: String,
    pub started: Instant,
}

pub async fn send_status(
    venue: ExchangeName,
    request: reqwest::RequestBuilder,
) -> Result<Fetched, ExchangeError> {
    let started = Instant::now();
    match request.send().await {
        Err(err) => {
            push(http_row(
                venue,
                Call::Status,
                None,
                started.elapsed(),
                &err.to_string(),
            ));
            Err(err.into())
        }
        Ok(response) => {
            let status = response.status();
            if status.is_success() {
                Ok(Fetched {
                    status: status.as_u16(),
                    body: response.text().await.unwrap_or_default(),
                    started,
                })
            } else {
                finish_err(venue, Call::Status, started, response).await?;
                unreachable!()
            }
        }
    }
}

async fn finish(
    venue: ExchangeName,
    call: Call,
    started: Instant,
    response: reqwest::Response,
) -> Result<Fetched, ExchangeError> {
    let status = response.status();
    if status.is_success() {
        Ok(Fetched {
            status: status.as_u16(),
            body: response.text().await.unwrap_or_default(),
            started,
        })
    } else {
        finish_err(venue, call, started, response).await
    }
}

async fn finish_err(
    venue: ExchangeName,
    call: Call,
    started: Instant,
    response: reqwest::Response,
) -> Result<Fetched, ExchangeError> {
    let status = response.status();
    let retry_after = response.headers().get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok()).and_then(|s| s.parse().ok());
    let body = response.text().await.unwrap_or_default();
    let detail = venue_message(status.as_u16(), &body);
    push(http_row(
        venue,
        call,
        Some(status.as_u16()),
        started.elapsed(),
        &detail,
    ));
    if matches!(call, Call::OrderBook) && (status.as_u16() == 429
        || venue == ExchangeName::Tabdeal && serde_json::from_str::<Value>(&body).ok()
            .is_some_and(|v| v["code"] == 1216 || v["code"] == "1216")) {
        return Err(ExchangeError::RateLimited { retry_after, detail });
    }
    Err(ExchangeError::Api(detail))
}

fn http_row(
    venue: ExchangeName,
    call: Call,
    status: Option<u16>,
    elapsed: Duration,
    detail: &str,
) -> LogRow {
    LogRow {
        time: clock(),
        kind: "http".into(),
        exchange: format!("{venue:?}"),
        endpoint: format!("{}/{:?}", call.name(), venue),
        status: status.map(|code| code.to_string()).unwrap_or_default(),
        duration: format!("{}ms", elapsed.as_millis()),
        detail: redact(detail),
    }
}

fn push(row: LogRow) {
    let hub = hub();
    {
        let mut rows = hub.rows.lock().expect("request log");
        if rows.len() == CAP {
            rows.pop_front();
        }
        rows.push_back(row);
    }
    publish(hub);
}

fn publish(hub: &Hub) {
    let rows = hub
        .rows
        .lock()
        .expect("request log")
        .iter()
        .rev()
        .cloned()
        .collect();
    hub.tx.send_replace(LogBoard { rows });
}

fn clock() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

fn venue_message(status: u16, body: &str) -> String {
    if let Ok(value) = serde_json::from_str::<Value>(body)
        && let Some(text) = collect_detail(&value)
    {
        return redact(&text);
    }
    let trimmed = body.trim();
    if trimmed.is_empty() {
        format!("HTTP {status}")
    } else {
        redact(&trimmed.chars().take(500).collect::<String>())
    }
}

fn collect_detail(value: &Value) -> Option<String> {
    match value {
        Value::String(text) if !text.is_empty() => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().filter_map(collect_detail).collect();
            (!parts.is_empty()).then(|| parts.join("; "))
        }
        Value::Object(map) => {
            for key in [
                "message",
                "detail",
                "error",
                "msg",
                "description",
                "reason",
                "non_field_errors",
                "errors",
            ] {
                if let Some(found) = map.get(key).and_then(collect_detail) {
                    return Some(found);
                }
            }
            let mut parts = Vec::new();
            for (key, item) in map {
                if matches!(
                    key.as_str(),
                    "success" | "status" | "result" | "data" | "code"
                ) {
                    continue;
                }
                if let Some(found) = collect_detail(item) {
                    parts.push(format!("{key}: {found}"));
                }
            }
            if !parts.is_empty() {
                return Some(parts.join("; "));
            }
            map.get("code").and_then(collect_detail)
        }
        _ => None,
    }
}

fn redact(text: &str) -> String {
    text.split_whitespace()
        .map(|word| {
            if looks_secret(word) {
                "[redacted]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn looks_secret(word: &str) -> bool {
    let trimmed = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_' && c != '.');
    trimmed.len() >= 32
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/' | '='))
}
