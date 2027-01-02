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

/// Anonymous platform tag sent with stats reports. Android APK builds use
/// "android"; desktop exe builds use "desktop". Never contains identity data.
#[cfg(target_os = "android")]
pub const REPORT_PLATFORM: &str = "android";
#[cfg(not(target_os = "android"))]
pub const REPORT_PLATFORM: &str = "desktop";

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

/// Builds the `/api/v1/online` payload. `platform` is an anonymous client
/// type tag (`desktop` / `android`); old servers can ignore it.
pub fn build_online_payload(base_client_id: &str, action: &str, account_key: &str) -> Value {
    json!({
        "client_id": get_scoped_client_id(base_client_id, account_key),
        "action": action,
        "platform": REPORT_PLATFORM,
    })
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
    let data = request_data(
        client,
        api_base,
        reqwest::Method::POST,
        PATH_ONLINE,
        Some(build_online_payload(base_client_id, action, account_key)),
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

/// Optional strategy metadata attached to a successful grab report.
/// Contains no account identity fields; only anonymous strategy/shape data.
#[derive(Debug, Clone, Default)]
pub struct GrabReportStrategy {
    pub wave_mode: String,
    pub run_count: usize,
    pub interval_ms: u64,
    pub advance_ms: i64,
    pub shot_index: usize,
    pub rtt_ms: Option<f64>,
}

/// Builds the `/api/v1/grab` payload. Strategy fields are optional and only
/// included when present; old servers can ignore them.
pub fn build_grab_payload(
    client_id: &str,
    exchange_id: &str,
    account_key: &str,
    request_id: &str,
    strategy: Option<&GrabReportStrategy>,
) -> Value {
    let scoped = get_scoped_client_id(client_id, account_key);
    let mut payload = json!({
        "client_id": scoped,
        "exchange_id": exchange_id,
        "request_id": request_id,
        "platform": REPORT_PLATFORM,
    });
    if let (Some(map), Some(strategy)) = (payload.as_object_mut(), strategy) {
        if !strategy.wave_mode.trim().is_empty() {
            map.insert("wave_mode".to_string(), json!(strategy.wave_mode));
        }
        map.insert("run_count".to_string(), json!(strategy.run_count));
        map.insert("interval_ms".to_string(), json!(strategy.interval_ms));
        map.insert("advance_ms".to_string(), json!(strategy.advance_ms));
        map.insert("shot_index".to_string(), json!(strategy.shot_index));
        if let Some(rtt_ms) = strategy.rtt_ms {
            if rtt_ms.is_finite() {
                map.insert("rtt_ms".to_string(), json!(rtt_ms));
            }
        }
    }
    payload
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
        None,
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
    strategy: Option<GrabReportStrategy>,
) {
    if api_base.trim().is_empty() {
        return;
    }

    tokio::spawn(async move {
        let payload = build_grab_payload(
            &base_client_id,
            &exchange_id,
            &account_key,
            &request_id,
            strategy.as_ref(),
        );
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

    #[test]
    fn test_online_and_grab_payloads_include_platform_and_denomination() {
        if cfg!(target_os = "android") {
            assert_eq!(REPORT_PLATFORM, "android");
        } else {
            assert_eq!(REPORT_PLATFORM, "desktop");
        }

        let open = build_online_payload(
            "abcdef1234567890abcdef1234567890",
            "open",
            "account-a",
        );
        assert_eq!(open["platform"], REPORT_PLATFORM);
        assert_eq!(open["action"], "open");
        assert_eq!(
            open["client_id"],
            "abcdef1234567890abcdef1234567890-account-a"
        );
        let close = build_online_payload("base", "close", "");
        assert_eq!(close["platform"], REPORT_PLATFORM);
        assert_eq!(close["action"], "close");
        assert_eq!(close["client_id"], "base");

        for exchange_id in ["9", "10", "11"] {
            let grab = build_grab_payload("base", exchange_id, "", "g-test", None);
            assert_eq!(grab["platform"], REPORT_PLATFORM);
            assert_eq!(grab["exchange_id"], exchange_id);
            for forbidden in ["login_name", "user_id", "ses_id", "phone", "name"] {
                assert!(grab.get(forbidden).is_none(), "unexpected field {forbidden}");
            }
        }
    }

    #[test]
    fn test_grab_payload_includes_optional_strategy_fields_without_identity() {
        let strategy = GrabReportStrategy {
            wave_mode: "optimized".to_string(),
            run_count: 10,
            interval_ms: 100,
            advance_ms: 15,
            shot_index: 3,
            rtt_ms: Some(182.5),
        };
        let payload = build_grab_payload(
            "abcdef1234567890abcdef1234567890",
            "10",
            "account-a",
            "g-123",
            Some(&strategy),
        );
        assert_eq!(payload["exchange_id"], "10");
        assert_eq!(payload["request_id"], "g-123");
        assert_eq!(payload["platform"], REPORT_PLATFORM);
        assert_eq!(payload["wave_mode"], "optimized");
        assert_eq!(payload["run_count"], 10);
        assert_eq!(payload["interval_ms"], 100);
        assert_eq!(payload["advance_ms"], 15);
        assert_eq!(payload["shot_index"], 3);
        assert_eq!(payload["rtt_ms"], 182.5);
        assert!(payload["client_id"]
            .as_str()
            .unwrap()
            .starts_with("abcdef1234567890abcdef1234567890-account-a"));
        for forbidden in ["login_name", "user_id", "ses_id", "phone", "name"] {
            assert!(payload.get(forbidden).is_none(), "unexpected field {forbidden}");
        }
        let raw = payload.to_string();
        assert!(!raw.contains("13800138000"));
        assert!(!raw.contains("ses_xyz"));

        let legacy = build_grab_payload("base", "9", "", "g-old", None);
        assert_eq!(legacy["client_id"], "base");
        assert!(legacy.get("wave_mode").is_none());
        assert!(legacy.get("rtt_ms").is_none());
    }
}
