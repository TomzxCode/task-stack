//! HTTP client for the Agentic focus-stack API.
//!
//! The API surface mirrors Agentic's launcher client: list and pop the stack,
//! follow `/api/stack/stream`, and edit entries through `/api/stack/{id}`.

use std::collections::BTreeMap;
use std::fmt;
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION};
use reqwest::blocking::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_API_URL: &str = "http://127.0.0.1:8600";
pub const CLIENT_HEADER: &str = "X-Agentic-Client";
pub const ACTOR_HEADER: &str = "X-Agentic-Actor";

#[derive(Debug, Clone)]
pub struct AgenticError(pub String);

impl fmt::Display for AgenticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AgenticError {}

impl From<reqwest::Error> for AgenticError {
    fn from(value: reqwest::Error) -> Self {
        AgenticError(value.to_string())
    }
}

pub type AgenticResult<T> = Result<T, AgenticError>;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct AgenticTask {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct AgenticEntry {
    pub id: String,
    pub task_id: String,
    #[serde(default)]
    pub task: Option<AgenticTask>,
    #[serde(default)]
    pub position: i64,
    #[serde(default)]
    pub is_current: bool,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub deleted_at: Option<String>,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub last_current: Option<String>,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub execution_count: usize,
}

#[derive(Serialize)]
struct PushRequest<'a> {
    title: &'a str,
    description: &'a str,
    position: &'a str,
}

#[derive(Serialize)]
struct ReorderRequest<'a> {
    entry_id: &'a str,
    position: usize,
}

#[derive(Clone)]
pub struct AgenticClient {
    base_url: String,
    http: Arc<Client>,
}

impl AgenticClient {
    /// Build a client for `base_url`. Auth is read from `AGENTIC_AUTH_TOKEN`
    /// (or `AGENTIC_AUTH_API_TOKEN`).
    pub fn new(base_url: impl Into<String>) -> AgenticResult<Self> {
        let token = std::env::var("AGENTIC_AUTH_TOKEN")
            .ok()
            .filter(|t| !t.is_empty())
            .or_else(|| {
                std::env::var("AGENTIC_AUTH_API_TOKEN")
                    .ok()
                    .filter(|t| !t.is_empty())
            });
        Self::with_token(base_url, token.as_deref())
    }

    pub fn from_env() -> AgenticResult<Self> {
        let url = std::env::var("AGENTIC_API_URL").unwrap_or_else(|_| DEFAULT_API_URL.to_string());
        Self::new(url)
    }

    pub fn with_token(
        base_url: impl Into<String>,
        token: Option<&str>,
    ) -> AgenticResult<Self> {
        let base_url = base_url.into().trim_end_matches('/').to_string();
        let mut headers = HeaderMap::new();
        headers.insert(CLIENT_HEADER, HeaderValue::from_static("cli"));
        headers.insert(ACTOR_HEADER, HeaderValue::from_static("human"));
        if let Some(token) = token.filter(|t| !t.is_empty()) {
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|err| AgenticError(err.to_string()))?;
            value.set_sensitive(true);
            headers.insert(AUTHORIZATION, value);
        }
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(None)
            .default_headers(headers)
            .build()
            .map_err(AgenticError::from)?;
        Ok(AgenticClient {
            base_url,
            http: Arc::new(http),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    fn parse_entries(response: Response) -> AgenticResult<Vec<AgenticEntry>> {
        let status = response.status();
        let text = response.text().map_err(AgenticError::from)?;
        if !status.is_success() {
            return Err(AgenticError(format!(
                "Agentic API {} failed: {}",
                status,
                text.trim()
            )));
        }
        serde_json::from_str::<Vec<AgenticEntry>>(&text)
            .map_err(|err| AgenticError(format!("invalid Agentic stack response: {err}")))
    }

    fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> AgenticResult<Vec<AgenticEntry>> {
        let mut request = self
            .http
            .request(method, self.url(path))
            .timeout(Duration::from_secs(10));
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request.send().map_err(AgenticError::from)?;
        Self::parse_entries(response)
    }

    pub fn list_stack(&self) -> AgenticResult<Vec<AgenticEntry>> {
        self.request(reqwest::Method::GET, "/api/stack", None)
    }

    pub fn current(&self) -> AgenticResult<Option<AgenticEntry>> {
        let response = self
            .http
            .get(self.url("/api/stack/current"))
            .timeout(Duration::from_secs(10))
            .send()
            .map_err(AgenticError::from)?;
        let status = response.status();
        let text = response.text().map_err(AgenticError::from)?;
        if !status.is_success() {
            return Err(AgenticError(format!(
                "Agentic API {} failed: {}",
                status,
                text.trim()
            )));
        }
        if text.trim() == "null" || text.trim().is_empty() {
            return Ok(None);
        }
        serde_json::from_str::<AgenticEntry>(&text)
            .map(Some)
            .map_err(|err| AgenticError(format!("invalid Agentic stack response: {err}")))
    }

    pub fn push(
        &self,
        title: &str,
        position: &str,
        description: &str,
    ) -> AgenticResult<Vec<AgenticEntry>> {
        let payload = PushRequest {
            title,
            description,
            position,
        };
        let response = self
            .http
            .post(self.url("/api/stack"))
            .json(&payload)
            .timeout(Duration::from_secs(10))
            .send()
            .map_err(AgenticError::from)?;
        Self::parse_entries(response)
    }

    pub fn pop_stack(&self) -> AgenticResult<Vec<AgenticEntry>> {
        self.request(reqwest::Method::POST, "/api/stack/pop", None)
    }

    pub fn reorder(&self, entry_id: &str, position: usize) -> AgenticResult<Vec<AgenticEntry>> {
        let payload = ReorderRequest {
            entry_id,
            position,
        };
        let response = self
            .http
            .post(self.url("/api/stack/reorder"))
            .json(&payload)
            .timeout(Duration::from_secs(10))
            .send()
            .map_err(AgenticError::from)?;
        Self::parse_entries(response)
    }

    pub fn promote(&self, entry_id: &str) -> AgenticResult<Vec<AgenticEntry>> {
        self.request(
            reqwest::Method::POST,
            &format!("/api/stack/{entry_id}/promote"),
            None,
        )
    }

    pub fn update_entry(
        &self,
        entry_id: &str,
        title: Option<&str>,
        description: Option<&str>,
    ) -> AgenticResult<Vec<AgenticEntry>> {
        let mut body = BTreeMap::new();
        if let Some(title) = title {
            body.insert("title", Value::String(title.to_string()));
        }
        if let Some(description) = description {
            body.insert(
                "description",
                Value::String(description.to_string()),
            );
        }
        let response = self
            .http
            .patch(self.url(&format!("/api/stack/{entry_id}")))
            .json(&body)
            .timeout(Duration::from_secs(10))
            .send()
            .map_err(AgenticError::from)?;
        Self::parse_entries(response)
    }

    pub fn remove(&self, entry_id: &str) -> AgenticResult<()> {
        let response = self
            .http
            .delete(self.url(&format!("/api/stack/{entry_id}")))
            .timeout(Duration::from_secs(10))
            .send()
            .map_err(AgenticError::from)?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().unwrap_or_default();
            return Err(AgenticError(format!(
                "Agentic API {} failed: {}",
                status,
                text.trim()
            )));
        }
        Ok(())
    }

    /// Hold `/api/stack/stream` open and dispatch each stack snapshot.
    pub fn stream_stack(
        &self,
        mut on_snapshot: impl FnMut(Vec<AgenticEntry>),
    ) -> AgenticResult<()> {
        let response = self
            .http
            .get(self.url("/api/stack/stream"))
            .timeout(Duration::from_secs(45))
            .send()
            .map_err(AgenticError::from)?;
        let status = response.status();
        if !status.is_success() {
            let text = response.text().unwrap_or_default();
            return Err(AgenticError(format!(
                "Agentic API {} failed: {}",
                status,
                text.trim()
            )));
        }
        let mut decoder = SseDecoder::default();
        for line in BufReader::new(response).lines() {
            let line = line.map_err(|err| AgenticError(err.to_string()))?;
            if let Some(entries) = decoder.push_line(&line) {
                on_snapshot(entries);
            }
        }
        if let Some(entries) = decoder.flush() {
            on_snapshot(entries);
        }
        Ok(())
    }

    /// One-shot list helper for callers that just need the current snapshot.
    pub fn list_tasks(&self) -> AgenticResult<Vec<AgenticEntry>> {
        self.list_stack()
    }
}

/// Decode server-sent event lines into whole-stack snapshots.
#[derive(Default)]
pub struct SseDecoder {
    data: Vec<String>,
}

impl SseDecoder {
    pub fn push_line(&mut self, line: &str) -> Option<Vec<AgenticEntry>> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            return self.flush();
        }
        if let Some(rest) = line.strip_prefix("data:") {
            self.data.push(rest.trim_start().to_string());
        }
        None
    }

    pub fn flush(&mut self) -> Option<Vec<AgenticEntry>> {
        if self.data.is_empty() {
            return None;
        }
        let payload = self.data.join("\n");
        self.data.clear();
        serde_json::from_str::<Vec<AgenticEntry>>(&payload).ok()
    }
}

/// Collect all stack snapshots from a finite line stream (useful for tests).
pub fn sse_entries<'a, I>(lines: I) -> Vec<Vec<AgenticEntry>>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut decoder = SseDecoder::default();
    let mut snapshots = Vec::new();
    for line in lines {
        if let Some(entries) = decoder.push_line(line) {
            snapshots.push(entries);
        }
    }
    if let Some(entries) = decoder.flush() {
        snapshots.push(entries);
    }
    snapshots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, title: &str) -> AgenticEntry {
        AgenticEntry {
            id: id.to_string(),
            task_id: format!("t-{id}"),
            task: Some(AgenticTask {
                id: format!("t-{id}"),
                title: title.to_string(),
                description: String::new(),
            }),
            position: 0,
            is_current: true,
            created_at: None,
            deleted_at: None,
            started_at: None,
            last_current: None,
            duration: 0.0,
            execution_count: 0,
        }
    }

    #[test]
    fn decodes_snapshot_split_over_data_lines() {
        let payload = r#"[{"id":"a","task_id":"t-a","task":{"id":"t-a","title":"one"}}]"#;
        let first = format!("data: {}", &payload[..20]);
        let second = format!("data: {}", &payload[20..]);
        let lines = ["event: message", first.as_str(), second.as_str(), ""];
        let snapshots = sse_entries(lines);
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].len(), 1);
        assert_eq!(snapshots[0][0].id, "a");
        assert_eq!(snapshots[0][0].task.as_ref().unwrap().title, "one");
    }

    #[test]
    fn skips_pings_comments_and_non_list_payloads() {
        let lines = [
            ": ping - keep-alive",
            "",
            "event: message",
            r#"data: {"not": "a list"}"#,
            "",
            "event: message",
            "data: []",
            "",
        ];
        let snapshots = sse_entries(lines);
        assert_eq!(snapshots, vec![Vec::<AgenticEntry>::new()]);
    }

    #[test]
    fn reads_final_block_without_blank_line() {
        let payload = serde_json::to_string(&vec![entry("a", "one")]).unwrap();
        let line = format!("data: {payload}");
        let snapshots = sse_entries([line.as_str()]);
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0][0].id, "a");
    }
}
