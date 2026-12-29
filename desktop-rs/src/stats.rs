use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use uuid::Uuid;

use crate::api::now_ms;

const PATH_ONLINE: &str = "/api/v1/online";
const PATH_GRAB: &str = "/api/v1/grab";
const PATH_STATS: &str = "/api/v1/stats";

const TIMEOUT_SECS: u64 = 3;
const CLOSE_TIMEOUT_SECS: u64 = 1;
const RETRY_DELAYS_SECS: &[u64] = &[1, 3, 5];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatsSnapshot {
    pub online: i64,
    pub total: i64,
    pub by_type: HashMap<String, i64>,
    pub stats_enabled: bool,
}

pub fn build_stats_client() -> Client {
    Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .connect_timeout(Duration::from_secs(TIMEOUT_SECS))
        .build()
        .unwrap_or_else(|_| Client::new())
}

/// Builds per-account client_id scoped to device UUID + sanitized account key (max 64 chars).
pub fn get_scoped_client_id(base_client_id: &str, account_key: &str) -> String {
    let raw = account_key.trim();
    if raw.is_empty() {
        return base_client_id.to_string();
    }
    let safe: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect();
    if safe.is_empty() {
        return base_client_id.to_string();
    }
    let prefix: String = base_client_id.chars().take(32).collect();
    let combined = format!("{prefix}-{safe}");
    combined.chars().take(64).collect()
}

fn build_url(api_base: &str, path: &str) -> String {
    format!("{}{}", api_base.trim().trim_end_matches('/'), path)
}

async fn request_data(
    client: &Client,
    api_base: &str,
    method: reqwest::Method,
    path: &str,
    payload: Option<Value>,
    timeout_secs: u64,
) -> Option<Value> {
    let base = api_base.trim();
    if base.is_empty() {
        return None;
    }
    let url = build_url(base, path);
    let mut builder = client.request(method, &url).timeout(Duration::from_secs(timeout_secs));
    if let Some(body) = payload {
        builder = builder.json(&body);
    }
    let resp = builder.send().await.ok()?;
    let body: Value = resp.json().await.ok()?;
    if body.get("code").and_then(Value::as_i64) == Some(0) {
        return body.get("data").cloned();
    }
    None
}

pub async fn report_online(
    client: &Client,
    api_base: &str,
    base_client_id: &str,
    action: &str,
    account_key: &str,
) -> Option<i64> {
    let timeout = if action == "close" {
        CLOSE_TIMEOUT_SECS
    } else {
        TIMEOUT_SECS
    };
    let scoped = get_scoped_client_id(base_client_id, account_key);
    let data = request_data(
        client,
        api_base,
        reqwest::Method::POST,
        PATH_ONLINE,
        Some(json!({ "client_id": scoped, "action": action })),
        timeout,
    )
    .await?;
    data.get("online").and_then(Value::as_i64)
}

pub async fn report_offline(
    client: &Client,
    api_base: &str,
    base_client_id: &str,
    account_key: &str,
) -> Option<i64> {
    report_online(client, api_base, base_client_id, "close", account_key).await
}

pub fn spawn_report_grab(
    client: Client,
    api_base: String,
    base_client_id: String,
    exchange_id: String,
    account_key: String,
) {
    let uid = Uuid::new_v4().simple().to_string();
    let request_id = format!("g-{}-{}", now_ms(), &uid[..16]);
    spawn_report_grab_with_request_id(
        client,
        api_base,
        base_client_id,
        exchange_id,
        account_key,
        request_id,
    );
}

/// Submits one grab success using the request_id emitted by the grab engine.
///
/// The ID is generated once per successful response and reused across retries,
/// so the statistics service can deduplicate transport retries.
pub fn spawn_report_grab_with_request_id(
    client: Client,
    api_base: String,
    base_client_id: String,
    exchange_id: String,
    account_key: String,
    request_id: String,
) {
    if api_base.trim().is_empty() {
        return;
    }
    let scoped = get_scoped_client_id(&base_client_id, &account_key);

    tokio::spawn(async move {
        let payload = json!({
            "client_id": scoped,
            "exchange_id": exchange_id,
            "request_id": request_id,
        });
        for &delay in std::iter::once(&0_u64).chain(RETRY_DELAYS_SECS.iter()) {
            if delay > 0 {
                tokio::time::sleep(Duration::from_secs(delay)).await;
            }
            if request_data(
                &client,
                &api_base,
                reqwest::Method::POST,
                PATH_GRAB,
                Some(payload.clone()),
                TIMEOUT_SECS,
            )
            .await
            .is_some()
            {
                return;
            }
        }
    });
}

pub async fn fetch_stats(client: &Client, api_base: &str) -> Option<StatsSnapshot> {
    let data = request_data(
        client,
        api_base,
        reqwest::Method::GET,
        PATH_STATS,
        None,
        TIMEOUT_SECS,
    )
    .await?;
    let obj = data.as_object()?;
    let by_type_obj = obj.get("by_type").and_then(Value::as_object);
    let mut by_type = HashMap::new();
    for k in ["9", "10", "11"] {
        let val = by_type_obj
            .and_then(|m| m.get(k))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        by_type.insert(k.to_string(), val);
    }
    let stats_enabled = obj
        .get("stats_enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    Some(StatsSnapshot {
        online: obj.get("online").and_then(Value::as_i64).unwrap_or(0),
        total: obj.get("total").and_then(Value::as_i64).unwrap_or(0),
        by_type,
        stats_enabled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scoped_client_id() {
        let cid = "abcdef1234567890abcdef1234567890";
        assert_eq!(get_scoped_client_id(cid, ""), cid);
        let scoped = get_scoped_client_id(cid, "user@name!123");
        assert!(scoped.starts_with(&format!("{cid}-")));
        assert!(!scoped.contains('@'));
        assert!(!scoped.contains('!'));
        assert!(scoped.len() <= 64);
    }

    #[tokio::test]
    async fn test_fail_silent_when_disabled_or_unreachable() {
        let client = build_stats_client();
        assert!(report_online(&client, "", "abc", "open", "u1").await.is_none());
        assert!(fetch_stats(&client, "").await.is_none());
        assert!(report_online(&client, "http://127.0.0.1:9", "abc", "open", "u1")
            .await
            .is_none());
    }
}
