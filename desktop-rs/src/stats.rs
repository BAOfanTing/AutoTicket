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
const PATH_RUN_LOGS: &str = "/api/v1/run-logs";

/// Per-request timeout for run-log uploads (payloads can be much larger than
/// the tiny online/grab reports).
const UPLOAD_TIMEOUT_SECS: u64 = 8;
/// At most 3 retries (4 total attempts), only for explicit transient errors.
const UPLOAD_RETRY_DELAYS_MS: &[u64] = &[500, 1_000, 2_000];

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

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunLogUploadErrorKind {
    /// Statistics service base URL is empty.
    Config,
    /// Transport/connect error.
    Network,
    /// Request timeout.
    Timeout,
    /// HTTP 5xx/429 or malformed server response.
    Server,
    /// HTTP 4xx or non-zero business code.
    Business,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunLogUploadError {
    pub kind: RunLogUploadErrorKind,
    pub message: String,
    pub retryable: bool,
    pub http_status: Option<u16>,
    pub business_code: Option<i64>,
}

impl RunLogUploadError {
    fn new(
        kind: RunLogUploadErrorKind,
        message: impl Into<String>,
        retryable: bool,
        http_status: Option<u16>,
        business_code: Option<i64>,
    ) -> Self {
        Self {
            kind,
            message: message.into(),
            retryable,
            http_status,
            business_code,
        }
    }
}

impl std::fmt::Display for RunLogUploadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for RunLogUploadError {}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UploadRunLogResponse {
    pub upload_id: String,
    pub run_id: String,
    pub uploaded_at: String,
}

/// Uploads one sanitized run-log JSON document to `POST /api/v1/run-logs`.
///
/// * The same `run_id` is reused for every retry, so the server can dedupe
///   idempotently.
/// * Only explicit transient errors (network, timeout, HTTP 429/5xx) are
///   retried, with at most 3 retries (4 total attempts).
/// * `api_base` empty returns a clear `Config` error and never panics.
pub async fn upload_run_log(
    client: &Client,
    api_base: &str,
    payload: &Value,
) -> Result<UploadRunLogResponse, RunLogUploadError> {
    upload_run_log_with(
        client,
        api_base,
        payload,
        Duration::from_secs(UPLOAD_TIMEOUT_SECS),
        UPLOAD_RETRY_DELAYS_MS,
    )
    .await
}

async fn upload_run_log_with(
    client: &Client,
    api_base: &str,
    payload: &Value,
    timeout: Duration,
    retry_delays_ms: &[u64],
) -> Result<UploadRunLogResponse, RunLogUploadError> {
    let base = api_base.trim();
    if base.is_empty() {
        return Err(RunLogUploadError::new(
            RunLogUploadErrorKind::Config,
            "未配置统计服务地址，无法上传运行日志",
            false,
            None,
            None,
        ));
    }
    let url = build_url(base, PATH_RUN_LOGS);
    let max_attempts = 1 + retry_delays_ms.len();
    let mut last_error: Option<RunLogUploadError> = None;

    for attempt in 0..max_attempts {
        if attempt > 0 {
            let delay = retry_delays_ms.get(attempt - 1).copied().unwrap_or(0);
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
            }
        }
        match upload_run_log_once(client, &url, payload, timeout).await {
            Ok(response) => return Ok(response),
            Err(error) => {
                let can_retry = error.retryable && attempt + 1 < max_attempts;
                last_error = Some(error);
                if !can_retry {
                    break;
                }
            }
        }
    }

    Err(last_error.unwrap_or_else(|| {
        RunLogUploadError::new(
            RunLogUploadErrorKind::Network,
            "上传运行日志失败",
            false,
            None,
            None,
        )
    }))
}

async fn upload_run_log_once(
    client: &Client,
    url: &str,
    payload: &Value,
    timeout: Duration,
) -> Result<UploadRunLogResponse, RunLogUploadError> {
    let response = match client
        .post(url)
        .timeout(timeout)
        .json(payload)
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => {
            if error.is_timeout() {
                return Err(RunLogUploadError::new(
                    RunLogUploadErrorKind::Timeout,
                    format!("上传超时: {error}"),
                    true,
                    None,
                    None,
                ));
            }
            return Err(RunLogUploadError::new(
                RunLogUploadErrorKind::Network,
                format!("网络错误: {error}"),
                true,
                None,
                None,
            ));
        }
    };

    let status = response.status();
    let status_code = status.as_u16();
    let body_text = match response.text().await {
        Ok(text) => text,
        Err(error) => {
            if error.is_timeout() {
                return Err(RunLogUploadError::new(
                    RunLogUploadErrorKind::Timeout,
                    format!("读取上传响应超时: {error}"),
                    true,
                    Some(status_code),
                    None,
                ));
            }
            return Err(RunLogUploadError::new(
                RunLogUploadErrorKind::Network,
                format!("读取上传响应失败: {error}"),
                true,
                Some(status_code),
                None,
            ));
        }
    };
    let body: Option<Value> = serde_json::from_str(&body_text).ok();
    let server_message = body
        .as_ref()
        .and_then(|value| value.get("message").or_else(|| value.get("msg")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|msg| !msg.is_empty())
        .map(str::to_string);

    if !status.is_success() {
        let retryable = status_code == 429 || status.is_server_error();
        let kind = if retryable {
            RunLogUploadErrorKind::Server
        } else {
            RunLogUploadErrorKind::Business
        };
        let label = if retryable {
            "服务器错误"
        } else {
            "请求被服务端拒绝"
        };
        let message = match server_message {
            Some(detail) => format!("{label} (HTTP {status_code}): {detail}"),
            None => format!("{label} (HTTP {status_code})"),
        };
        return Err(RunLogUploadError::new(
            kind,
            message,
            retryable,
            Some(status_code),
            None,
        ));
    }

    let Some(body) = body else {
        return Err(RunLogUploadError::new(
            RunLogUploadErrorKind::Server,
            "服务器响应不是合法 JSON",
            false,
            Some(status_code),
            None,
        ));
    };

    match body.get("code").and_then(Value::as_i64) {
        Some(0) => {}
        Some(code) => {
            let message = match server_message {
                Some(detail) => format!("业务错误 (code={code}): {detail}"),
                None => format!("业务错误 (code={code})"),
            };
            return Err(RunLogUploadError::new(
                RunLogUploadErrorKind::Business,
                message,
                false,
                Some(status_code),
                Some(code),
            ));
        }
        None => {
            return Err(RunLogUploadError::new(
                RunLogUploadErrorKind::Server,
                "服务器响应缺少业务 code",
                false,
                Some(status_code),
                None,
            ));
        }
    }

    let data = body.get("data");
    let upload_id = data
        .and_then(|value| value.get("upload_id"))
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if upload_id.is_empty() {
        return Err(RunLogUploadError::new(
            RunLogUploadErrorKind::Server,
            "服务器响应缺少 upload_id",
            false,
            Some(status_code),
            None,
        ));
    }
    let run_id = data
        .and_then(|value| value.get("run_id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let uploaded_at = data
        .and_then(|value| value.get("uploaded_at"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    Ok(UploadRunLogResponse {
        upload_id,
        run_id,
        uploaded_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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

    type UploadHandler = Arc<
        dyn Fn(usize, &Value) -> (u16, Value, Duration) + Send + Sync,
    >;

    struct UploadMock {
        base_url: String,
        requests: Arc<std::sync::Mutex<Vec<(String, Value)>>>,
        stop: tokio_util::sync::CancellationToken,
    }

    impl Drop for UploadMock {
        fn drop(&mut self) {
            self.stop.cancel();
        }
    }

    async fn start_upload_mock<F>(handler: F) -> UploadMock
    where
        F: Fn(usize, &Value) -> (u16, Value, Duration) + Send + Sync + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
        let requests_clone = requests.clone();
        let handler: UploadHandler = Arc::new(handler);
        let stop = tokio_util::sync::CancellationToken::new();
        let stop_loop = stop.clone();
        let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    biased;
                    _ = stop_loop.cancelled() => break,
                    accepted = listener.accept() => accepted,
                };
                let Ok((mut stream, _)) = accepted else {
                    continue;
                };
                let handler = handler.clone();
                let requests = requests_clone.clone();
                let counter = counter.clone();
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let mut header_end = None;
                    while header_end.is_none() {
                        let mut chunk = [0_u8; 4096];
                        let Ok(read) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if read == 0 {
                            return;
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                        header_end = buffer
                            .windows(4)
                            .position(|window| window == b"\r\n\r\n");
                    }
                    let header_end = header_end.unwrap();
                    let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
                    let mut lines = header_text.split("\r\n");
                    let path = lines
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or("")
                        .to_string();
                    let mut content_length = 0_usize;
                    for line in lines {
                        if let Some((name, value)) = line.split_once(':') {
                            if name.eq_ignore_ascii_case("content-length") {
                                content_length = value.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let body_start = header_end + 4;
                    while buffer.len() < body_start + content_length {
                        let mut chunk = [0_u8; 4096];
                        let Ok(read) = stream.read(&mut chunk).await else {
                            return;
                        };
                        if read == 0 {
                            break;
                        }
                        buffer.extend_from_slice(&chunk[..read]);
                    }
                    let body_end = (body_start + content_length).min(buffer.len());
                    let payload: Value =
                        serde_json::from_slice(&buffer[body_start..body_end]).unwrap_or(Value::Null);
                    if let Ok(mut log) = requests.lock() {
                        log.push((path, payload.clone()));
                    }
                    let index = counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                    let (status, reply, delay) = handler(index, &payload);
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    let body = serde_json::to_vec(&reply).unwrap_or_default();
                    let header = format!(
                        "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        status,
                        body.len()
                    );
                    let _ = stream.write_all(header.as_bytes()).await;
                    let _ = stream.write_all(&body).await;
                    let _ = stream.shutdown().await;
                });
            }
        });
        UploadMock {
            base_url: format!("http://{address}"),
            requests,
            stop,
        }
    }

    fn sample_run_log_payload() -> Value {
        json!({
            "schema_version": 1,
            "run_id": "11111111-2222-4333-8444-555555555555",
            "app_version": "2.0.1",
            "platform": "windows",
            "client_id": "abcdef1234567890abcdef1234567890",
        })
    }

    #[tokio::test]
    async fn test_upload_run_log_empty_base_url_returns_clear_config_error() {
        let client = build_stats_client();
        let err = upload_run_log(&client, "   ", &sample_run_log_payload())
            .await
            .unwrap_err();
        assert_eq!(err.kind, RunLogUploadErrorKind::Config);
        assert!(!err.retryable);
        assert!(err.message.contains("未配置统计服务地址"));
    }

    #[tokio::test]
    async fn test_upload_run_log_success_parses_upload_id() {
        let mock = start_upload_mock(|_index, payload| {
            let run_id = payload["run_id"].as_str().unwrap_or("").to_string();
            (
                200,
                json!({
                    "code": 0,
                    "message": "success",
                    "data": {
                        "upload_id": "ul-abc123",
                        "run_id": run_id,
                        "uploaded_at": "2027-01-02T04:00:00.000Z"
                    }
                }),
                Duration::ZERO,
            )
        })
        .await;
        let client = build_stats_client();
        let resp = upload_run_log(&client, &mock.base_url, &sample_run_log_payload())
            .await
            .unwrap();
        assert_eq!(resp.upload_id, "ul-abc123");
        assert_eq!(resp.run_id, "11111111-2222-4333-8444-555555555555");
        assert_eq!(resp.uploaded_at, "2027-01-02T04:00:00.000Z");
        let requests = mock.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].0, "/api/v1/run-logs");
        assert_eq!(
            requests[0].1["run_id"],
            "11111111-2222-4333-8444-555555555555"
        );
    }

    #[tokio::test]
    async fn test_upload_run_log_business_error_is_not_retried() {
        let mock = start_upload_mock(|_index, _payload| {
            (
                200,
                json!({"code": 1001, "message": "run_id duplicated", "data": null}),
                Duration::ZERO,
            )
        })
        .await;
        let client = build_stats_client();
        let err = upload_run_log_with(
            &client,
            &mock.base_url,
            &sample_run_log_payload(),
            Duration::from_secs(3),
            &[],
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind, RunLogUploadErrorKind::Business);
        assert_eq!(err.business_code, Some(1001));
        assert!(!err.retryable);
        assert!(err.message.contains("run_id duplicated"));
        assert_eq!(mock.requests.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_upload_run_log_retries_transient_errors_only() {
        let mock = start_upload_mock(|index, payload| {
            if index == 1 {
                (
                    503,
                    json!({"code": 503, "message": "temporarily unavailable"}),
                    Duration::ZERO,
                )
            } else {
                (
                    200,
                    json!({
                        "code": 0,
                        "message": "success",
                        "data": {
                            "upload_id": "ul-retry-ok",
                            "run_id": payload["run_id"],
                            "uploaded_at": "2027-01-02T04:00:00.000Z"
                        }
                    }),
                    Duration::ZERO,
                )
            }
        })
        .await;
        let client = build_stats_client();
        let resp = upload_run_log_with(
            &client,
            &mock.base_url,
            &sample_run_log_payload(),
            Duration::from_secs(3),
            &[0, 0, 0],
        )
        .await
        .unwrap();
        assert_eq!(resp.upload_id, "ul-retry-ok");
        assert_eq!(mock.requests.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn test_upload_run_log_server_error_max_three_retries_then_fail() {
        let mock = start_upload_mock(|_index, _payload| {
            (
                500,
                json!({"code": 500, "message": "server error"}),
                Duration::ZERO,
            )
        })
        .await;
        let client = build_stats_client();
        let err = upload_run_log_with(
            &client,
            &mock.base_url,
            &sample_run_log_payload(),
            Duration::from_secs(3),
            &[0, 0, 0],
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind, RunLogUploadErrorKind::Server);
        assert!(err.retryable);
        assert_eq!(err.http_status, Some(500));
        // 1 initial attempt + 3 retries = 4 requests, all with the same run_id.
        let requests = mock.requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        for (_, payload) in requests.iter() {
            assert_eq!(
                payload["run_id"],
                "11111111-2222-4333-8444-555555555555"
            );
        }
    }

    #[tokio::test]
    async fn test_upload_run_log_http_400_is_business_error_without_retry() {
        let mock = start_upload_mock(|_index, _payload| {
            (
                400,
                json!({"code": 400, "message": "invalid run_id"}),
                Duration::ZERO,
            )
        })
        .await;
        let client = build_stats_client();
        let err = upload_run_log_with(
            &client,
            &mock.base_url,
            &sample_run_log_payload(),
            Duration::from_secs(3),
            &[0, 0, 0],
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind, RunLogUploadErrorKind::Business);
        assert!(!err.retryable);
        assert_eq!(err.http_status, Some(400));
        assert_eq!(mock.requests.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn test_upload_run_log_timeout_is_classified_as_timeout() {
        let mock = start_upload_mock(|_index, _payload| {
            (
                200,
                json!({"code": 0, "message": "success", "data": {}}),
                Duration::from_millis(400),
            )
        })
        .await;
        let client = build_stats_client();
        let err = upload_run_log_with(
            &client,
            &mock.base_url,
            &sample_run_log_payload(),
            Duration::from_millis(120),
            &[],
        )
        .await
        .unwrap_err();
        assert_eq!(err.kind, RunLogUploadErrorKind::Timeout);
        assert!(err.retryable);
        assert!(err.message.contains("超时"));
    }
}
