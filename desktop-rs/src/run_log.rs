//! Run-log capture, local persistence, privacy sanitization and upload.
//!
//! One `RunLogSession` belongs to exactly one exchange task (one `run_id`).
//! It is fed only by structured engine events / `RunSummary` from that task,
//! never by the frontend DOM or global log strings.

use chrono::{SecondsFormat, Utc};
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use uuid::Uuid;

use crate::constants::{get_app_data_dir, CURRENT_VERSION};
use crate::engine::{EngineLog, RunClockInfo, RunSummary, ShotDiagnostic, ShotOutcome, TerminalReason};
use crate::stats;

pub const RUN_LOG_SCHEMA_VERSION: u32 = 1;
pub const MAX_RUN_LOGS: usize = 20;
pub const RUN_LOGS_DIR_NAME: &str = "run_logs";
pub const MAX_EVENT_MESSAGE_CHARS: usize = 500;
pub const MAX_RUN_LOG_EVENTS: usize = 1000;
const MAX_GENERIC_STRING_CHARS: usize = 1024;
const MAX_PREWARM_ERROR_CHARS: usize = 300;
const MAX_RESPONSE_DATE_CHARS: usize = 64;
const REDACTED: &str = "[REDACTED]";
const REDACTED_PHONE: &str = "[REDACTED_PHONE]";

#[cfg(target_os = "android")]
pub const RUN_LOG_PLATFORM: &str = "android";
#[cfg(target_os = "windows")]
pub const RUN_LOG_PLATFORM: &str = "windows";
#[cfg(not(any(target_os = "android", target_os = "windows")))]
pub const RUN_LOG_PLATFORM: &str = "desktop";

pub fn current_platform() -> &'static str {
    RUN_LOG_PLATFORM
}

pub fn new_run_id() -> String {
    Uuid::new_v4().to_string()
}

fn format_iso(now: chrono::DateTime<Utc>) -> String {
    now.to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub fn now_utc_iso() -> String {
    format_iso(Utc::now())
}

// ==================== Data structures ====================

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunLogConfig {
    pub exchange_id: String,
    pub run_count: usize,
    pub interval_ms: u64,
    pub wave_mode: String,
}

/// Clock telemetry from the real calibration result. Every field is nullable
/// so unavailable data is `null` rather than a fake zero.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RunLogClock {
    pub source: Option<String>,
    pub offset_ms: Option<f64>,
    pub min_rtt_ms: Option<f64>,
    pub confidence_ms: Option<f64>,
    pub probe_success_count: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct RunLogConnection {
    pub prewarm_success: Option<bool>,
    pub prewarm_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunLogSummaryData {
    pub planned_shots: usize,
    pub sent_shots: usize,
    pub cancelled_shots: usize,
    pub success_count: usize,
    pub breaker_reason: Option<String>,
    pub cancelled_by_caller: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunLogShot {
    pub shot_index: usize,
    pub planned_launch_unix_ms: i64,
    /// `None` when the shot was cancelled before send (no real launch moment).
    pub actual_launch_unix_ms: Option<i64>,
    pub estimated_server_arrival_unix_ms: Option<i64>,
    pub rtt_ms: Option<f64>,
    pub response_date: Option<String>,
    pub business_code: Option<String>,
    pub business_msg: Option<String>,
    pub outcome: ShotOutcome,
    pub circuit_breaker_tripped: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunLogEvent {
    /// ISO8601 UTC timestamp with milliseconds.
    pub timestamp: String,
    pub timestamp_unix_ms: i64,
    pub level: String,
    #[serde(rename = "type")]
    pub event_type: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunLogRecord {
    pub schema_version: u32,
    pub run_id: String,
    pub app_version: String,
    pub platform: String,
    /// ISO8601 UTC, e.g. `2027-01-02T04:00:00.000Z`.
    pub started_at: String,
    pub started_at_unix_ms: i64,
    pub finished_at: Option<String>,
    pub finished_at_unix_ms: Option<i64>,
    /// ISO8601 with local offset (target exchange time), plus Unix ms.
    pub target_server_time: Option<String>,
    pub target_server_time_unix_ms: Option<i64>,
    /// Anonymous device-level client_id only; never scoped with account keys.
    pub client_id: Option<String>,
    pub config: RunLogConfig,
    pub clock: RunLogClock,
    pub connection: RunLogConnection,
    pub summary: Option<RunLogSummaryData>,
    pub shots: Vec<RunLogShot>,
    pub events: Vec<RunLogEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RunLogUploadMeta {
    pub upload_id: String,
    pub uploaded_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunLogEnvelope {
    pub record: RunLogRecord,
    #[serde(default)]
    pub upload: Option<RunLogUploadMeta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunLogSummaryView {
    pub run_id: String,
    pub schema_version: u32,
    pub app_version: String,
    pub platform: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub target_server_time: Option<String>,
    pub exchange_id: String,
    pub run_count: usize,
    pub interval_ms: u64,
    pub wave_mode: String,
    pub planned_shots: Option<usize>,
    pub sent_shots: Option<usize>,
    pub cancelled_shots: Option<usize>,
    pub success_count: Option<usize>,
    pub breaker_reason: Option<String>,
    pub cancelled_by_caller: Option<bool>,
    pub shots_count: usize,
    pub events_count: usize,
    pub clock_source: Option<String>,
    pub uploaded: bool,
    pub upload_id: Option<String>,
    pub uploaded_at: Option<String>,
}

impl RunLogSummaryView {
    pub fn from_envelope(envelope: &RunLogEnvelope) -> Self {
        let record = &envelope.record;
        let summary = record.summary.as_ref();
        Self {
            run_id: record.run_id.clone(),
            schema_version: record.schema_version,
            app_version: record.app_version.clone(),
            platform: record.platform.clone(),
            started_at: Some(record.started_at.clone()),
            finished_at: record.finished_at.clone(),
            target_server_time: record.target_server_time.clone(),
            exchange_id: record.config.exchange_id.clone(),
            run_count: record.config.run_count,
            interval_ms: record.config.interval_ms,
            wave_mode: record.config.wave_mode.clone(),
            planned_shots: summary.map(|s| s.planned_shots),
            sent_shots: summary.map(|s| s.sent_shots),
            cancelled_shots: summary.map(|s| s.cancelled_shots),
            success_count: summary.map(|s| s.success_count),
            breaker_reason: summary.and_then(|s| s.breaker_reason.clone()),
            cancelled_by_caller: summary.map(|s| s.cancelled_by_caller),
            shots_count: record.shots.len(),
            events_count: record.events.len(),
            clock_source: record.clock.source.clone(),
            uploaded: envelope.upload.is_some(),
            upload_id: envelope.upload.as_ref().map(|u| u.upload_id.clone()),
            uploaded_at: envelope.upload.as_ref().map(|u| u.uploaded_at.clone()),
        }
    }

    pub fn from_record(record: &RunLogRecord, upload: Option<&RunLogUploadMeta>) -> Self {
        let envelope = RunLogEnvelope {
            record: record.clone(),
            upload: upload.cloned(),
        };
        Self::from_envelope(&envelope)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct RunLogUploadResult {
    pub run_id: String,
    pub upload_id: String,
    pub uploaded_at: String,
    pub already_uploaded: bool,
}

#[derive(Debug)]
pub enum RunLogUploadFailure {
    Busy,
    InvalidRunId,
    NotFound(String),
    Local(String),
    Upload(stats::RunLogUploadError),
}

impl std::fmt::Display for RunLogUploadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy => write!(f, "该运行日志正在上传或处理中，请稍后重试"),
            Self::InvalidRunId => write!(f, "无效的 run_id"),
            Self::NotFound(message) => write!(f, "{message}"),
            Self::Local(message) => write!(f, "{message}"),
            Self::Upload(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for RunLogUploadFailure {}

// ==================== Sanitization ====================

static SENSITIVE_KV_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r#"(?i)["']?\b(request_id|requestid|login_name|loginname|user_id|userid|ses_id|sesid|password|passwd|pwd|sms_code|smscode|token|access_token|refresh_token|authorization|real_name|sensitive_name|phone|mobile|name|sign|dec_key|session_key|key)\b["']?\s*[=:]\s*("[^"]*"|'[^']*'|[^\s,;}\]&]+)"#,
    )
    .expect("valid sensitive key-value regex")
});

static BEARER_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]+").expect("valid bearer regex")
});

const FORBIDDEN_KEYS: &[&str] = &[
    "raw_response",
    "account_id",
    "request_id",
    "requestid",
    "login_name",
    "loginname",
    "user_id",
    "userid",
    "ses_id",
    "sesid",
    "password",
    "passwd",
    "pwd",
    "phone",
    "mobile",
    "real_name",
    "sensitive_name",
    "name",
    "sms_code",
    "smscode",
    "token",
    "access_token",
    "refresh_token",
    "authorization",
    "cookie",
    "session",
    "session_key",
    "secret",
    "private_key",
    "sign",
    "dec_key",
    "key",
];

fn is_forbidden_key(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    FORBIDDEN_KEYS.iter().any(|forbidden| *forbidden == lower)
}

fn string_limit_for_key(key: &str) -> usize {
    match key {
        "message" | "error" | "business_msg" => MAX_EVENT_MESSAGE_CHARS,
        "prewarm_error" => MAX_PREWARM_ERROR_CHARS,
        "response_date" => MAX_RESPONSE_DATE_CHARS,
        "business_code" | "breaker_reason" => 64,
        "level" => 16,
        "source" => 32,
        "type" => 32,
        _ => MAX_GENERIC_STRING_CHARS,
    }
}

#[derive(Debug, Clone, Default)]
pub struct Sanitizer {
    literals: Vec<String>,
}

impl Sanitizer {
    pub fn new(literals: &[String]) -> Self {
        let mut list: Vec<String> = literals
            .iter()
            .map(|value| value.trim().to_string())
            .filter(|value| value.chars().count() >= 3)
            .collect();
        list.sort_by_key(|value| std::cmp::Reverse(value.chars().count()));
        list.dedup();
        Self { literals: list }
    }

    pub fn sanitize_text(&self, input: &str) -> String {
        let mut out = SENSITIVE_KV_RE
            .replace_all(input, |caps: &regex::Captures| {
                // Already redacted values stay untouched so repeated sanitization
                // (finish -> save -> upload) is idempotent.
                if caps[2].starts_with("[REDACTED") {
                    caps[0].to_string()
                } else {
                    format!("{}={}", &caps[1], REDACTED)
                }
            })
            .into_owned();
        out = BEARER_RE.replace_all(&out, "Bearer [REDACTED]").into_owned();
        out = redact_phone_numbers(&out);
        for literal in &self.literals {
            if out.contains(literal.as_str()) {
                out = out.replace(literal.as_str(), REDACTED);
            }
        }
        out = redact_phone_numbers(&out);
        out
    }

    pub fn text(&self, input: &str, max_chars: usize) -> String {
        limit_chars(&self.sanitize_text(input), max_chars)
    }
}

pub fn limit_chars(input: &str, max_chars: usize) -> String {
    if input.chars().count() <= max_chars {
        return input.to_string();
    }
    let mut out: String = input.chars().take(max_chars).collect();
    out.push('…');
    out
}

fn redact_phone_numbers(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut out = String::with_capacity(input.len());
    let mut index = 0;
    while index < len {
        if chars[index] == '1'
            && index + 11 <= len
            && ('3'..='9').contains(&chars[index + 1])
            && (0..11).all(|offset| chars[index + offset].is_ascii_digit())
        {
            let next_is_digit = index + 11 < len && chars[index + 11].is_ascii_digit();
            let prev_is_digit = index > 0 && chars[index - 1].is_ascii_digit();
            let has_country_prefix = !prev_is_digit
                || (index >= 2
                    && chars[index - 2] == '8'
                    && chars[index - 1] == '6'
                    && (index == 2
                        || !chars[index - 3].is_ascii_digit()
                        || chars[index - 3] == '+'));
            if !next_is_digit && has_country_prefix {
                out.push_str(REDACTED_PHONE);
                index += 11;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn sanitize_client_id(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(64)
        .collect()
}

fn sanitize_value(value: &Value, sanitizer: &Sanitizer) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                if is_forbidden_key(key) {
                    out.insert(key.clone(), Value::String(REDACTED.to_string()));
                    continue;
                }
                let sanitized = match child {
                    Value::String(text) => {
                        Value::String(sanitizer.text(text, string_limit_for_key(key)))
                    }
                    other => sanitize_value(other, sanitizer),
                };
                out.insert(key.clone(), sanitized);
            }
            Value::Object(out)
        }
        Value::Array(items) => {
            Value::Array(items.iter().map(|item| sanitize_value(item, sanitizer)).collect())
        }
        Value::String(text) => Value::String(sanitizer.text(text, MAX_GENERIC_STRING_CHARS)),
        other => other.clone(),
    }
}

/// Defense-in-depth sanitization applied to the full run-log JSON before
/// saving locally and again right before upload.
pub fn sanitize_record_value(value: &Value, literals: &[String]) -> Value {
    sanitize_value(value, &Sanitizer::new(literals))
}

fn terminal_reason_name(reason: &TerminalReason) -> String {
    serde_json::to_value(reason)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".to_string())
}

impl RunLogSummaryData {
    pub fn from_run_summary(summary: &RunSummary) -> Self {
        Self {
            planned_shots: summary.planned_shots,
            sent_shots: summary.sent_shots,
            cancelled_shots: summary.cancelled_shots,
            success_count: summary.success_count,
            breaker_reason: summary.breaker_reason.as_ref().map(terminal_reason_name),
            cancelled_by_caller: summary.cancelled_by_caller,
        }
    }
}

// ==================== Session ====================

pub struct RunLogSession {
    record: RunLogRecord,
    sanitizer: Sanitizer,
}

impl RunLogSession {
    pub fn start(
        run_id: String,
        config: RunLogConfig,
        target_server_time: Option<(String, i64)>,
        client_id: Option<String>,
        sensitive_literals: &[String],
    ) -> Self {
        let now = Utc::now();
        let sanitizer = Sanitizer::new(sensitive_literals);
        let record = RunLogRecord {
            schema_version: RUN_LOG_SCHEMA_VERSION,
            run_id,
            app_version: CURRENT_VERSION.to_string(),
            platform: current_platform().to_string(),
            started_at: format_iso(now),
            started_at_unix_ms: now.timestamp_millis(),
            finished_at: None,
            finished_at_unix_ms: None,
            target_server_time: target_server_time.as_ref().map(|(iso, _)| iso.clone()),
            target_server_time_unix_ms: target_server_time.as_ref().map(|(_, ms)| *ms),
            client_id: client_id
                .map(|value| sanitize_client_id(&value))
                .filter(|value| !value.is_empty()),
            config,
            clock: RunLogClock::default(),
            connection: RunLogConnection::default(),
            summary: None,
            shots: Vec::new(),
            events: Vec::new(),
        };
        Self { record, sanitizer }
    }

    pub fn run_id(&self) -> &str {
        &self.record.run_id
    }

    pub fn record_shot(&mut self, diagnostic: &ShotDiagnostic) {
        // Shots cancelled before send never actually launched: keep the real
        // planned time but record no actual launch time so launch-deviation
        // analysis is not polluted by the cancellation moment.
        let actual_launch_unix_ms = if matches!(
            &diagnostic.outcome,
            ShotOutcome::CancelledBeforeSend
        ) {
            None
        } else {
            Some(diagnostic.actual_launch_unix_ms)
        };
        let shot = RunLogShot {
            shot_index: diagnostic.shot_index,
            planned_launch_unix_ms: diagnostic.planned_launch_unix_ms,
            actual_launch_unix_ms,
            estimated_server_arrival_unix_ms: diagnostic.estimated_server_arrival_unix_ms,
            rtt_ms: diagnostic.rtt_ms.filter(|value| value.is_finite()),
            response_date: diagnostic
                .response_date
                .as_deref()
                .map(|value| self.sanitizer.text(value, MAX_RESPONSE_DATE_CHARS)),
            business_code: diagnostic
                .business_code
                .as_deref()
                .map(|value| self.sanitizer.text(value, 64)),
            business_msg: diagnostic
                .business_msg
                .as_deref()
                .map(|value| self.sanitizer.text(value, MAX_EVENT_MESSAGE_CHARS)),
            outcome: diagnostic.outcome.clone(),
            circuit_breaker_tripped: diagnostic.circuit_breaker_tripped,
            error: diagnostic
                .error
                .as_deref()
                .map(|value| self.sanitizer.text(value, MAX_EVENT_MESSAGE_CHARS)),
        };
        self.record.shots.push(shot);
    }

    pub fn record_event(&mut self, level: &str, event_type: &str, message: &str) {
        if self.record.events.len() >= MAX_RUN_LOG_EVENTS {
            return;
        }
        let now = Utc::now();
        self.record.events.push(RunLogEvent {
            timestamp: format_iso(now),
            timestamp_unix_ms: now.timestamp_millis(),
            level: self.sanitizer.text(level, 16),
            event_type: self.sanitizer.text(event_type, 32),
            message: self.sanitizer.text(message, MAX_EVENT_MESSAGE_CHARS),
        });
    }

    pub fn record_engine_log(&mut self, log: &EngineLog) {
        let event_type = if log.stage.trim().is_empty() {
            "engine"
        } else {
            log.stage.as_str()
        };
        self.record_event(&log.level, event_type, &log.message);
    }

    pub fn record_circuit_open(&mut self, reason: &TerminalReason, message: &str) {
        self.record_event(
            "warn",
            "circuit_breaker",
            &format!("熔断触发 {}: {message}", terminal_reason_name(reason)),
        );
    }

    /// Finalizes the record using the real `RunSummary` returned by the engine.
    pub fn finish(mut self, summary: &RunSummary) -> RunLogRecord {
        let now = Utc::now();
        self.record.finished_at = Some(format_iso(now));
        self.record.finished_at_unix_ms = Some(now.timestamp_millis());
        self.record.clock = match summary.clock.as_ref() {
            Some(info) => clock_from_info(info),
            None => RunLogClock::default(),
        };
        self.record.connection = RunLogConnection {
            prewarm_success: summary.prewarm_success,
            prewarm_error: summary
                .prewarm_error
                .as_deref()
                .map(|value| self.sanitizer.text(value, MAX_PREWARM_ERROR_CHARS)),
        };
        self.record.summary = Some(RunLogSummaryData::from_run_summary(summary));
        self.record.shots.sort_by_key(|shot| shot.shot_index);

        let value = serde_json::to_value(&self.record).unwrap_or(Value::Null);
        let sanitized = sanitize_record_value(&value, &self.sanitizer.literals);
        serde_json::from_value(sanitized).unwrap_or(self.record)
    }
}

fn clock_from_info(info: &RunClockInfo) -> RunLogClock {
    RunLogClock {
        source: info
            .source
            .and_then(|source| serde_json::to_value(source).ok())
            .and_then(|value| value.as_str().map(str::to_string)),
        offset_ms: info.offset_ms.filter(|value| value.is_finite()),
        min_rtt_ms: info.min_rtt_ms.filter(|value| value.is_finite()),
        confidence_ms: info.confidence_ms.filter(|value| value.is_finite()),
        probe_success_count: info.probe_success_count,
    }
}

// ==================== Local persistence ====================

static RUN_LOG_LOCKS: Lazy<Mutex<HashSet<String>>> = Lazy::new(|| Mutex::new(HashSet::new()));

struct RunLogLock {
    run_id: String,
}

impl Drop for RunLogLock {
    fn drop(&mut self) {
        let mut locks = RUN_LOG_LOCKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        locks.remove(&self.run_id);
    }
}

fn lock_run_id(run_id: &str) -> Option<RunLogLock> {
    let mut locks = RUN_LOG_LOCKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if locks.contains(run_id) {
        return None;
    }
    locks.insert(run_id.to_string());
    Some(RunLogLock {
        run_id: run_id.to_string(),
    })
}

fn is_run_id_locked(run_id: &str) -> bool {
    let locks = RUN_LOG_LOCKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    locks.contains(run_id)
}

pub fn valid_run_id(run_id: &str) -> bool {
    !run_id.is_empty()
        && run_id.len() <= 64
        && run_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

pub fn run_logs_dir() -> PathBuf {
    get_app_data_dir().join(RUN_LOGS_DIR_NAME)
}

fn run_log_path(dir: &Path, run_id: &str) -> PathBuf {
    dir.join(format!("{run_id}.json"))
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建运行日志目录失败: {e}"))?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("run_log.json");
    let tmp_path = path.with_file_name(format!(
        "{file_name}.tmp-{}",
        Uuid::new_v4().simple()
    ));
    let write_result = (|| -> Result<(), String> {
        let mut file =
            fs::File::create(&tmp_path).map_err(|e| format!("写入临时日志文件失败: {e}"))?;
        file.write_all(bytes)
            .map_err(|e| format!("写入运行日志失败: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("刷盘运行日志失败: {e}"))?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(error);
    }
    if let Err(error) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("原子替换运行日志失败: {error}"));
    }
    Ok(())
}

fn serialize_envelope(envelope: &RunLogEnvelope) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(envelope).map_err(|e| format!("序列化运行日志失败: {e}"))
}

pub fn save_run_log_in(dir: &Path, record: &RunLogRecord) -> Result<PathBuf, String> {
    if !valid_run_id(&record.run_id) {
        return Err("无效的 run_id".to_string());
    }
    let _lock = lock_run_id(&record.run_id).ok_or_else(|| "该运行日志正在保存或上传中".to_string())?;
    let value = serde_json::to_value(record).map_err(|e| format!("序列化运行日志失败: {e}"))?;
    let sanitized = sanitize_record_value(&value, &[]);
    let sanitized_record: RunLogRecord = serde_json::from_value(sanitized)
        .map_err(|e| format!("运行日志结构校验失败: {e}"))?;
    let envelope = RunLogEnvelope {
        record: sanitized_record,
        upload: None,
    };
    let path = run_log_path(dir, &record.run_id);
    let bytes = serialize_envelope(&envelope)?;
    atomic_write(&path, &bytes)?;
    let _ = cleanup_old_run_logs_in(dir, MAX_RUN_LOGS);
    Ok(path)
}

pub fn save_run_log_record(record: &RunLogRecord) -> Result<PathBuf, String> {
    save_run_log_in(&run_logs_dir(), record)
}

pub fn load_run_log_envelope_in(dir: &Path, run_id: &str) -> Result<RunLogEnvelope, String> {
    if !valid_run_id(run_id) {
        return Err("无效的 run_id".to_string());
    }
    let path = run_log_path(dir, run_id);
    let text = fs::read_to_string(&path).map_err(|e| format!("读取运行日志失败: {e}"))?;
    serde_json::from_str::<RunLogEnvelope>(&text).map_err(|e| format!("解析运行日志失败: {e}"))
}

pub fn load_run_log_envelope(run_id: &str) -> Result<RunLogEnvelope, String> {
    load_run_log_envelope_in(&run_logs_dir(), run_id)
}

fn load_envelopes_sorted(dir: &Path) -> Vec<(PathBuf, RunLogEnvelope)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut envelopes = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !file_name.ends_with(".json") {
            continue;
        }
        let stem = file_name.trim_end_matches(".json");
        if !valid_run_id(stem) {
            continue;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(envelope) = serde_json::from_str::<RunLogEnvelope>(&text) else {
            continue;
        };
        if envelope.record.run_id != stem {
            continue;
        }
        envelopes.push((path, envelope));
    }
    envelopes.sort_by(|left, right| {
        let left_key = (
            left.1
                .record
                .finished_at_unix_ms
                .unwrap_or(left.1.record.started_at_unix_ms),
            left.1.record.started_at_unix_ms,
            left.1.record.run_id.clone(),
        );
        let right_key = (
            right
                .1
                .record
                .finished_at_unix_ms
                .unwrap_or(right.1.record.started_at_unix_ms),
            right.1.record.started_at_unix_ms,
            right.1.record.run_id.clone(),
        );
        right_key.cmp(&left_key)
    });
    envelopes
}

pub fn list_recent_summaries_in(dir: &Path, limit: usize) -> Vec<RunLogSummaryView> {
    load_envelopes_sorted(dir)
        .into_iter()
        .take(limit)
        .map(|(_, envelope)| RunLogSummaryView::from_envelope(&envelope))
        .collect()
}

pub fn list_recent_summaries(limit: usize) -> Vec<RunLogSummaryView> {
    list_recent_summaries_in(&run_logs_dir(), limit)
}

pub fn latest_summary() -> Option<RunLogSummaryView> {
    list_recent_summaries(1).into_iter().next()
}

/// Keeps the newest `keep` logs; locked (uploading/writing) records are never
/// deleted even if they are older.
pub fn cleanup_old_run_logs_in(dir: &Path, keep: usize) -> usize {
    let envelopes = load_envelopes_sorted(dir);
    let mut removed = 0_usize;
    for (index, (path, envelope)) in envelopes.into_iter().enumerate() {
        if index < keep {
            continue;
        }
        let run_id = envelope.record.run_id;
        if is_run_id_locked(&run_id) {
            continue;
        }
        if fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

pub fn cleanup_old_run_logs(keep: usize) -> usize {
    cleanup_old_run_logs_in(&run_logs_dir(), keep)
}

fn write_upload_meta_locked(
    dir: &Path,
    mut envelope: RunLogEnvelope,
    meta: RunLogUploadMeta,
) -> Result<RunLogEnvelope, String> {
    envelope.upload = Some(meta);
    let path = run_log_path(dir, &envelope.record.run_id);
    let bytes = serialize_envelope(&envelope)?;
    atomic_write(&path, &bytes)?;
    Ok(envelope)
}

// ==================== Upload ====================

pub async fn upload_saved_run_log_in(
    client: &reqwest::Client,
    api_base: &str,
    base_client_id: &str,
    dir: &Path,
    run_id: &str,
) -> Result<RunLogUploadResult, RunLogUploadFailure> {
    if !valid_run_id(run_id) {
        return Err(RunLogUploadFailure::InvalidRunId);
    }
    let _lock = lock_run_id(run_id).ok_or(RunLogUploadFailure::Busy)?;
    let envelope = match load_run_log_envelope_in(dir, run_id) {
        Ok(envelope) => envelope,
        Err(error) => {
            let path_exists = run_log_path(dir, run_id).exists();
            if !path_exists {
                return Err(RunLogUploadFailure::NotFound(
                    "运行日志不存在或尚未保存".to_string(),
                ));
            }
            return Err(RunLogUploadFailure::Local(error));
        }
    };
    if let Some(upload) = &envelope.upload {
        return Ok(RunLogUploadResult {
            run_id: envelope.record.run_id.clone(),
            upload_id: upload.upload_id.clone(),
            uploaded_at: upload.uploaded_at.clone(),
            already_uploaded: true,
        });
    }

    let mut record_value = serde_json::to_value(&envelope.record)
        .map_err(|e| RunLogUploadFailure::Local(format!("序列化运行日志失败: {e}")))?;
    // Only the anonymous device-level client_id is attached; never scoped
    // with any account identity.
    let anonymous_client_id = sanitize_client_id(base_client_id.trim());
    if let Some(map) = record_value.as_object_mut() {
        if anonymous_client_id.is_empty() {
            map.insert("client_id".to_string(), Value::Null);
        } else {
            map.insert(
                "client_id".to_string(),
                Value::String(anonymous_client_id),
            );
        }
    }
    let payload = sanitize_record_value(&record_value, &[]);

    let response = stats::upload_run_log(client, api_base, &payload)
        .await
        .map_err(RunLogUploadFailure::Upload)?;
    if !response.run_id.trim().is_empty() && response.run_id.trim() != envelope.record.run_id {
        return Err(RunLogUploadFailure::Local(
            "服务端返回的 run_id 与本地记录不一致".to_string(),
        ));
    }
    let uploaded_at = if response.uploaded_at.trim().is_empty() {
        now_utc_iso()
    } else {
        limit_chars(response.uploaded_at.trim(), 64)
    };
    let meta = RunLogUploadMeta {
        upload_id: limit_chars(response.upload_id.trim(), 128),
        uploaded_at,
    };
    write_upload_meta_locked(dir, envelope, meta.clone())
        .map_err(|e| RunLogUploadFailure::Local(format!("上传成功但写入本地标记失败: {e}")))?;

    Ok(RunLogUploadResult {
        run_id: run_id.to_string(),
        upload_id: meta.upload_id,
        uploaded_at: meta.uploaded_at,
        already_uploaded: false,
    })
}

pub async fn upload_saved_run_log(
    client: &reqwest::Client,
    api_base: &str,
    base_client_id: &str,
    run_id: &str,
) -> Result<RunLogUploadResult, RunLogUploadFailure> {
    upload_saved_run_log_in(client, api_base, base_client_id, &run_logs_dir(), run_id).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "autoticket_run_log_{label}_{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample_config() -> RunLogConfig {
        RunLogConfig {
            exchange_id: "10".to_string(),
            run_count: 10,
            interval_ms: 100,
            wave_mode: "optimized".to_string(),
        }
    }

    fn sample_shot(index: usize) -> ShotDiagnostic {
        ShotDiagnostic {
            account_id: "profile-secret-id".to_string(),
            request_id: format!("g-request-{index}"),
            shot_index: index,
            planned_launch_unix_ms: 1_767_326_400_000 + index as i64 * 100,
            actual_launch_unix_ms: 1_767_326_400_000 + index as i64 * 100 + 2,
            estimated_server_arrival_unix_ms: Some(1_767_326_400_000 + index as i64 * 100 + 30),
            rtt_ms: Some(45.5),
            response_date: Some("Sat, 02 Jan 2027 04:00:00 GMT".to_string()),
            business_code: Some("0".to_string()),
            business_msg: Some("兑换成功".to_string()),
            outcome: ShotOutcome::Success,
            circuit_breaker_tripped: false,
            raw_response: Some(
                r#"{"result":"0","phone":"13800138000","login_name":"user_secret"}"#.to_string(),
            ),
            error: None,
        }
    }

    fn sample_summary() -> RunSummary {
        RunSummary {
            planned_shots: 10,
            sent_shots: 8,
            cancelled_shots: 2,
            success_count: 1,
            breaker_reason: Some(TerminalReason::SuccessTargetReached),
            cancelled_by_caller: false,
            clock: Some(RunClockInfo {
                source: Some(crate::engine::ClockSource::JsonMilliseconds),
                offset_ms: Some(12.5),
                min_rtt_ms: Some(45.5),
                confidence_ms: Some(23.75),
                probe_success_count: Some(4),
            }),
            prewarm_success: Some(true),
            prewarm_error: None,
        }
    }

    fn start_sample_session() -> RunLogSession {
        RunLogSession::start(
            new_run_id(),
            sample_config(),
            Some(("2027-01-02T12:00:00.000+08:00".to_string(), 1_767_326_400_000)),
            Some("abcdef1234567890abcdef1234567890".to_string()),
            &[
                "13800138000".to_string(),
                "user_secret".to_string(),
                "ses_secret_value".to_string(),
            ],
        )
    }

    async fn start_upload_mock<F>(handler: F) -> (String, Arc<Mutex<Vec<Value>>>, tokio_util::sync::CancellationToken)
    where
        F: Fn(usize, &Value) -> (u16, Value, Duration) + Send + Sync + 'static,
    {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let requests_clone = requests.clone();
        let handler = Arc::new(handler);
        let stop = tokio_util::sync::CancellationToken::new();
        let stop_loop = stop.clone();
        let counter = Arc::new(AtomicUsize::new(0));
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
                        header_end = buffer.windows(4).position(|w| w == b"\r\n\r\n");
                    }
                    let header_end = header_end.unwrap();
                    let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
                    let mut content_length = 0_usize;
                    for line in header_text.split("\r\n").skip(1) {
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
                    requests.lock().unwrap().push(payload.clone());
                    let index = counter.fetch_add(1, Ordering::SeqCst) + 1;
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
        (format!("http://{address}"), requests, stop)
    }

    fn success_reply(payload: &Value, upload_id: &str) -> (u16, Value, Duration) {
        (
            200,
            json!({
                "code": 0,
                "message": "success",
                "data": {
                    "upload_id": upload_id,
                    "run_id": payload["run_id"],
                    "uploaded_at": "2027-01-02T04:05:06.000Z"
                }
            }),
            Duration::ZERO,
        )
    }

    #[test]
    fn test_normal_session_generates_complete_json() {
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_shot(&sample_shot(0));
        session.record_event("info", "clock_sync", "主校准完成");
        session.record_event("info", "prewarm", "长连接预热完成");
        session.record_event("info", "prepare", "已提前完成 10 个请求准备");
        let record = session.finish(&sample_summary());
        let value = serde_json::to_value(&record).unwrap();

        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["run_id"], run_id);
        assert_eq!(value["app_version"], CURRENT_VERSION);
        assert_eq!(
            value["platform"],
            if cfg!(target_os = "android") {
                "android"
            } else if cfg!(target_os = "windows") {
                "windows"
            } else {
                "desktop"
            }
        );
        assert!(value["started_at"].as_str().unwrap().ends_with('Z'));
        assert!(value["finished_at"].as_str().unwrap().ends_with('Z'));
        assert!(value["started_at_unix_ms"].as_i64().unwrap() > 0);
        assert_eq!(value["target_server_time_unix_ms"], 1_767_326_400_000_i64);
        assert_eq!(value["client_id"], "abcdef1234567890abcdef1234567890");
        assert_eq!(value["config"]["exchange_id"], "10");
        assert_eq!(value["config"]["run_count"], 10);
        assert_eq!(value["config"]["interval_ms"], 100);
        assert_eq!(value["config"]["wave_mode"], "optimized");
        assert_eq!(value["clock"]["source"], "json_milliseconds");
        assert_eq!(value["clock"]["offset_ms"], 12.5);
        assert_eq!(value["clock"]["min_rtt_ms"], 45.5);
        assert_eq!(value["clock"]["confidence_ms"], 23.75);
        assert_eq!(value["clock"]["probe_success_count"], 4);
        assert_eq!(value["connection"]["prewarm_success"], true);
        assert!(value["connection"]["prewarm_error"].is_null());
        assert_eq!(value["summary"]["planned_shots"], 10);
        assert_eq!(value["summary"]["sent_shots"], 8);
        assert_eq!(value["summary"]["cancelled_shots"], 2);
        assert_eq!(value["summary"]["success_count"], 1);
        assert_eq!(value["summary"]["breaker_reason"], "success_target_reached");
        assert_eq!(value["summary"]["cancelled_by_caller"], false);
        assert_eq!(value["shots"].as_array().unwrap().len(), 1);
        assert_eq!(value["events"].as_array().unwrap().len(), 3);
        assert_eq!(value["events"][0]["type"], "clock_sync");
        assert_eq!(value["events"][1]["type"], "prewarm");
        assert_eq!(value["events"][2]["type"], "prepare");
        for event in value["events"].as_array().unwrap() {
            assert!(event["timestamp"].as_str().unwrap().ends_with('Z'));
            assert!(event["level"].is_string());
            assert!(event["message"].is_string());
        }
        // No identity / raw response in the structured record.
        let raw = value.to_string();
        assert!(!raw.contains("profile-secret-id"));
        assert!(!raw.contains("raw_response"));
        assert!(!raw.contains("13800138000"));
    }

    #[test]
    fn test_run_ids_are_unique_uuid_v4() {
        let a = start_sample_session();
        let b = start_sample_session();
        assert_ne!(a.run_id(), b.run_id());
        let parsed = Uuid::parse_str(a.run_id()).unwrap();
        assert_eq!(parsed.get_version_num(), 4);
    }

    #[test]
    fn test_shot_diagnostic_is_fully_captured_and_nulls_are_null() {
        let mut session = start_sample_session();
        let mut shot = sample_shot(2);
        shot.outcome = ShotOutcome::Terminal {
            reason: TerminalReason::SessionExpired,
        };
        shot.circuit_breaker_tripped = true;
        shot.estimated_server_arrival_unix_ms = None;
        shot.rtt_ms = None;
        shot.response_date = None;
        shot.business_code = None;
        shot.business_msg = None;
        shot.error = Some("HTTP 401 ses_id=abc123456".to_string());
        session.record_shot(&shot);
        let record = session.finish(&sample_summary());
        let value = serde_json::to_value(&record).unwrap();
        let captured = &value["shots"][0];
        assert_eq!(captured["shot_index"], 2);
        assert_eq!(captured["planned_launch_unix_ms"], shot.planned_launch_unix_ms);
        assert_eq!(captured["actual_launch_unix_ms"], shot.actual_launch_unix_ms);
        assert!(captured["estimated_server_arrival_unix_ms"].is_null());
        assert!(captured["rtt_ms"].is_null());
        assert!(captured["response_date"].is_null());
        assert!(captured["business_code"].is_null());
        assert!(captured["business_msg"].is_null());
        assert_eq!(captured["outcome"]["kind"], "terminal");
        assert_eq!(captured["outcome"]["reason"], "session_expired");
        assert_eq!(captured["circuit_breaker_tripped"], true);
        assert!(captured["error"].as_str().unwrap().contains("ses_id=[REDACTED]"));
        assert!(captured.get("raw_response").is_none());
        assert!(captured.get("account_id").is_none());
    }

    #[test]
    fn test_cancelled_before_send_shot_has_null_actual_launch() {
        let mut session = start_sample_session();
        let mut cancelled = sample_shot(1);
        cancelled.outcome = ShotOutcome::CancelledBeforeSend;
        cancelled.estimated_server_arrival_unix_ms = None;
        cancelled.rtt_ms = None;
        cancelled.response_date = None;
        cancelled.business_code = None;
        cancelled.business_msg = None;
        cancelled.error = Some("熔断后取消，未发送".to_string());
        let mut sent = sample_shot(2);
        sent.outcome = ShotOutcome::Success;
        session.record_shot(&cancelled);
        session.record_shot(&sent);

        let record = session.finish(&sample_summary());
        let value = serde_json::to_value(&record).unwrap();
        let shots = value["shots"].as_array().unwrap();
        let cancelled_json = &shots[0];
        assert_eq!(cancelled_json["shot_index"], 1);
        assert_eq!(
            cancelled_json["planned_launch_unix_ms"],
            cancelled.planned_launch_unix_ms
        );
        assert!(cancelled_json["actual_launch_unix_ms"].is_null());
        assert_eq!(cancelled_json["outcome"]["kind"], "cancelled_before_send");
        assert_eq!(cancelled_json["error"], "熔断后取消，未发送");
        // Real sent shots still keep their actual launch time.
        let sent_json = &shots[1];
        assert_eq!(sent_json["outcome"]["kind"], "success");
        assert_eq!(
            sent_json["actual_launch_unix_ms"],
            sent.actual_launch_unix_ms
        );

        // Round-trip through persisted JSON keeps the null.
        let dir = temp_dir("cancelled_actual");
        save_run_log_in(&dir, &record).unwrap();
        let envelope = load_run_log_envelope_in(&dir, &record.run_id).unwrap();
        assert!(envelope.record.shots[0].actual_launch_unix_ms.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_save_cancelled_record_and_reload() {
        let dir = temp_dir("cancel");
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_shot(&sample_shot(0));
        let summary = RunSummary {
            planned_shots: 10,
            sent_shots: 3,
            cancelled_shots: 7,
            success_count: 0,
            breaker_reason: None,
            cancelled_by_caller: true,
            clock: Some(RunClockInfo {
                source: None,
                offset_ms: None,
                min_rtt_ms: None,
                confidence_ms: None,
                probe_success_count: None,
            }),
            prewarm_success: None,
            prewarm_error: None,
        };
        let record = session.finish(&summary);
        let path = save_run_log_in(&dir, &record).unwrap();
        assert!(path.exists());
        let envelope = load_run_log_envelope_in(&dir, &run_id).unwrap();
        assert!(envelope.upload.is_none());
        assert_eq!(envelope.record.summary.as_ref().unwrap().cancelled_by_caller, true);
        assert!(envelope.record.clock.source.is_none());
        assert!(envelope.record.clock.offset_ms.is_none());
        assert!(envelope.record.clock.probe_success_count.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_save_circuit_breaker_record() {
        let dir = temp_dir("breaker");
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_circuit_open(&TerminalReason::RiskControlled, "HTTP 429 触发账号级熔断");
        let summary = RunSummary {
            planned_shots: 10,
            sent_shots: 2,
            cancelled_shots: 8,
            success_count: 0,
            breaker_reason: Some(TerminalReason::RiskControlled),
            cancelled_by_caller: false,
            clock: None,
            prewarm_success: Some(false),
            prewarm_error: Some("HTTP 503".to_string()),
        };
        let record = session.finish(&summary);
        save_run_log_in(&dir, &record).unwrap();
        let envelope = load_run_log_envelope_in(&dir, &run_id).unwrap();
        let summary = envelope.record.summary.as_ref().unwrap();
        assert_eq!(summary.breaker_reason.as_deref(), Some("risk_controlled"));
        assert_eq!(envelope.record.connection.prewarm_success, Some(false));
        assert_eq!(envelope.record.connection.prewarm_error.as_deref(), Some("HTTP 503"));
        assert_eq!(envelope.record.events.last().unwrap().event_type, "circuit_breaker");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cleanup_keeps_latest_20_and_never_deletes_locked() {
        let dir = temp_dir("cleanup");
        let mut ids = Vec::new();
        for index in 0..24 {
            let mut session = RunLogSession::start(
                format!("run-{index:04}"),
                sample_config(),
                None,
                None,
                &[],
            );
            session.record_event("info", "engine", "x");
            let mut summary = sample_summary();
            summary.success_count = 0;
            summary.breaker_reason = None;
            let record = session.finish(&summary);
            let path = run_log_path(&dir, &record.run_id);
            let envelope = RunLogEnvelope { record, upload: None };
            atomic_write(&path, &serialize_envelope(&envelope).unwrap()).unwrap();
            ids.push(format!("run-{index:04}"));
            std::thread::sleep(Duration::from_millis(2));
        }
        // Lock the oldest record to simulate an in-flight upload/write.
        let locked_id = ids[0].clone();
        let locked_guard = lock_run_id(&locked_id).unwrap();
        let removed = cleanup_old_run_logs_in(&dir, MAX_RUN_LOGS);
        // 24 records, keep 20 newest: 4 oldest would be removed but one is locked.
        assert_eq!(removed, 3);
        assert!(run_log_path(&dir, &locked_id).exists());
        for index in 1..4 {
            assert!(!run_log_path(&dir, &format!("run-{index:04}")).exists());
        }
        for index in 4..24 {
            assert!(run_log_path(&dir, &format!("run-{index:04}")).exists());
        }
        drop(locked_guard);
        let removed_after_unlock = cleanup_old_run_logs_in(&dir, MAX_RUN_LOGS);
        assert_eq!(removed_after_unlock, 1);
        assert_eq!(load_envelopes_sorted(&dir).len(), MAX_RUN_LOGS);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_restart_recovers_recent_records_newest_first() {
        let dir = temp_dir("restart");
        for (run_id, success, uploaded) in [
            ("run-older", 0usize, false),
            ("run-newer", 1usize, true),
        ] {
            let mut session = RunLogSession::start(
                run_id.to_string(),
                sample_config(),
                Some(("2027-01-02T12:00:00.000+08:00".to_string(), 1_767_326_400_000)),
                Some("client-abc".to_string()),
                &[],
            );
            session.record_shot(&sample_shot(0));
            let mut summary = sample_summary();
            summary.success_count = success;
            session.record_event("info", "engine", "done");
            let record = session.finish(&summary);
            save_run_log_in(&dir, &record).unwrap();
            if uploaded {
                let envelope = load_run_log_envelope_in(&dir, run_id).unwrap();
                write_upload_meta_locked(
                    &dir,
                    envelope,
                    RunLogUploadMeta {
                        upload_id: "ul-existing".to_string(),
                        uploaded_at: "2027-01-02T04:00:00.000Z".to_string(),
                    },
                )
                .unwrap();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // Simulate a fresh process reading the directory from scratch.
        let summaries = list_recent_summaries_in(&dir, MAX_RUN_LOGS);
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].run_id, "run-newer");
        assert_eq!(summaries[0].uploaded, true);
        assert_eq!(summaries[0].upload_id.as_deref(), Some("ul-existing"));
        assert_eq!(summaries[0].success_count, Some(1));
        assert_eq!(summaries[0].shots_count, 1);
        assert_eq!(summaries[1].run_id, "run-older");
        assert_eq!(summaries[1].uploaded, false);
        assert_eq!(summaries[1].success_count, Some(0));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sanitization_filters_sensitive_values_and_limits_length() {
        let mut session = RunLogSession::start(
            new_run_id(),
            sample_config(),
            None,
            Some("client-abc".to_string()),
            &[
                "13800138000".to_string(),
                "zhangsan_login".to_string(),
                "uid_987654".to_string(),
                "ses_abcdef123456".to_string(),
            ],
        );
        let mut shot = sample_shot(0);
        shot.business_msg = Some("用户手机号 13800138000 登录名 zhangsan_login 失败".to_string());
        shot.error = Some(
            "phone=13912345678 login_name:zhangsan_login user_id=uid_987654 ses_id=ses_abcdef123456 password=hunter2 token=abc.def.ghi".to_string(),
        );
        session.record_shot(&shot);
        let long_message = format!("token=leak_value {}", "x".repeat(1200));
        session.record_event("info", "shot", &long_message);
        session.record_event(
            "info",
            "shot",
            "抢到票了！request_id=g-request-secret shot_index=1",
        );
        session.record_event(
            "warn",
            "engine",
            r#"{"login_name":"zhangsan_login","password":"hunter2","real_name":"张三"}"#,
        );
        let mut summary = sample_summary();
        summary.prewarm_error = Some("connect failed phone 13800138000".to_string());
        let record = session.finish(&summary);
        let value = serde_json::to_value(&record).unwrap();
        let raw = value.to_string();
        for secret in [
            "13800138000",
            "13912345678",
            "zhangsan_login",
            "uid_987654",
            "ses_abcdef123456",
            "hunter2",
            "abc.def.ghi",
            "leak_value",
            "张三",
            "g-request-secret",
        ] {
            assert!(!raw.contains(secret), "secret leaked: {secret}");
        }
        assert!(raw.contains("[REDACTED_PHONE]"));
        assert!(value["events"][0]["message"].as_str().unwrap().chars().count() <= MAX_EVENT_MESSAGE_CHARS + 1);
        assert!(value["connection"]["prewarm_error"]
            .as_str()
            .unwrap()
            .contains("REDACTED"));
        // Defense-in-depth pass also redacts forbidden keys in arbitrary JSON.
        let cleaned = sanitize_record_value(
            &json!({"raw_response": "secret raw", "nested": {"ses_id": "x", "ok": 1}}),
            &[],
        );
        assert_eq!(cleaned["raw_response"], REDACTED);
        assert_eq!(cleaned["nested"]["ses_id"], REDACTED);
        assert_eq!(cleaned["nested"]["ok"], 1);
    }

    #[tokio::test]
    async fn test_upload_failure_keeps_local_record() {
        let dir = temp_dir("upload_fail");
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_shot(&sample_shot(0));
        let record = session.finish(&sample_summary());
        save_run_log_in(&dir, &record).unwrap();
        let before = fs::read_to_string(run_log_path(&dir, &run_id)).unwrap();

        let (base_url, requests, stop) = start_upload_mock(|_index, _payload| {
            (
                500,
                json!({"code": 500, "message": "server error"}),
                Duration::ZERO,
            )
        })
        .await;
        let client = crate::stats::build_stats_client();
        let err = upload_saved_run_log_in(&client, &base_url, "client-abc", &dir, &run_id)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("服务器错误"));
        assert_eq!(requests.lock().unwrap().len(), 4);
        let envelope = load_run_log_envelope_in(&dir, &run_id).unwrap();
        assert!(envelope.upload.is_none());
        let after = fs::read_to_string(run_log_path(&dir, &run_id)).unwrap();
        assert_eq!(before, after);
        stop.cancel();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_upload_success_records_upload_id_and_is_idempotent_locally() {
        let dir = temp_dir("upload_ok");
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_shot(&sample_shot(0));
        let record = session.finish(&sample_summary());
        save_run_log_in(&dir, &record).unwrap();

        let (base_url, requests, stop) = start_upload_mock(|_index, payload| {
            success_reply(payload, "ul-success-001")
        })
        .await;
        let client = crate::stats::build_stats_client();
        let result = upload_saved_run_log_in(
            &client,
            &base_url,
            "abcdef1234567890abcdef1234567890",
            &dir,
            &run_id,
        )
        .await
        .unwrap();
        assert_eq!(result.upload_id, "ul-success-001");
        assert_eq!(result.uploaded_at, "2027-01-02T04:05:06.000Z");
        assert!(!result.already_uploaded);
        assert_eq!(requests.lock().unwrap().len(), 1);
        // Uploaded payload includes only anonymous client_id and no secrets.
        let sent = requests.lock().unwrap()[0].clone();
        assert_eq!(sent["client_id"], "abcdef1234567890abcdef1234567890");
        assert_eq!(sent["run_id"], run_id);
        assert!(sent.get("upload").is_none());

        let envelope = load_run_log_envelope_in(&dir, &run_id).unwrap();
        let upload = envelope.upload.as_ref().unwrap();
        assert_eq!(upload.upload_id, "ul-success-001");
        assert_eq!(upload.uploaded_at, "2027-01-02T04:05:06.000Z");

        // Second call returns stored metadata without another HTTP request.
        let again = upload_saved_run_log_in(&client, &base_url, "other-client", &dir, &run_id)
            .await
            .unwrap();
        assert_eq!(again.upload_id, "ul-success-001");
        assert!(again.already_uploaded);
        assert_eq!(requests.lock().unwrap().len(), 1);
        stop.cancel();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_duplicate_click_is_blocked_while_upload_in_flight() {
        let dir = temp_dir("busy");
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_shot(&sample_shot(0));
        let record = session.finish(&sample_summary());
        save_run_log_in(&dir, &record).unwrap();

        let (base_url, _requests, stop) = start_upload_mock(|_index, payload| {
            (
                200,
                json!({
                    "code": 0,
                    "message": "success",
                    "data": {
                        "upload_id": "ul-slow",
                        "run_id": payload["run_id"],
                        "uploaded_at": "2027-01-02T04:05:06.000Z"
                    }
                }),
                Duration::from_millis(300),
            )
        })
        .await;
        let client = crate::stats::build_stats_client();
        let dir_clone = dir.clone();
        let base_clone = base_url.clone();
        let run_clone = run_id.clone();
        let first = tokio::spawn(async move {
            upload_saved_run_log_in(&client, &base_clone, "client-abc", &dir_clone, &run_clone)
                .await
        });
        // Wait until the first call has acquired the lock.
        for _ in 0..100 {
            if is_run_id_locked(&run_id) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(is_run_id_locked(&run_id));
        let client2 = crate::stats::build_stats_client();
        let second =
            upload_saved_run_log_in(&client2, &base_url, "client-abc", &dir, &run_id).await;
        assert!(matches!(second, Err(RunLogUploadFailure::Busy)));
        let first_result = first.await.unwrap().unwrap();
        assert_eq!(first_result.upload_id, "ul-slow");
        stop.cancel();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_upload_does_not_block_local_save_for_other_run() {
        let dir = temp_dir("nonblocking");
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_shot(&sample_shot(0));
        let record = session.finish(&sample_summary());
        save_run_log_in(&dir, &record).unwrap();

        let (base_url, _requests, stop) = start_upload_mock(|_index, payload| {
            (
                200,
                json!({
                    "code": 0,
                    "message": "success",
                    "data": {
                        "upload_id": "ul-bg",
                        "run_id": payload["run_id"],
                        "uploaded_at": "2027-01-02T04:05:06.000Z"
                    }
                }),
                Duration::from_millis(350),
            )
        })
        .await;
        let client = crate::stats::build_stats_client();
        let dir_clone = dir.clone();
        let base_clone = base_url.clone();
        let run_clone = run_id.clone();
        let upload_task = tokio::spawn(async move {
            upload_saved_run_log_in(&client, &base_clone, "client-abc", &dir_clone, &run_clone)
                .await
        });
        // While the upload is still sleeping on the network, a new run can
        // finish and persist its record immediately.
        let started = std::time::Instant::now();
        let mut other = RunLogSession::start(
            new_run_id(),
            sample_config(),
            None,
            Some("client-abc".to_string()),
            &[],
        );
        other.record_shot(&sample_shot(1));
        let other_record = other.finish(&sample_summary());
        let other_id = other_record.run_id.clone();
        save_run_log_in(&dir, &other_record).unwrap();
        assert!(started.elapsed() < Duration::from_millis(200));
        assert!(run_log_path(&dir, &other_id).exists());
        assert!(!upload_task.is_finished());
        assert_eq!(upload_task.await.unwrap().unwrap().upload_id, "ul-bg");
        stop.cancel();
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_upload_empty_stats_api_base_returns_clear_prompt() {
        let dir = temp_dir("empty_base");
        let mut session = start_sample_session();
        let run_id = session.run_id().to_string();
        session.record_shot(&sample_shot(0));
        let record = session.finish(&sample_summary());
        save_run_log_in(&dir, &record).unwrap();
        let client = crate::stats::build_stats_client();
        let err = upload_saved_run_log_in(&client, "  ", "client-abc", &dir, &run_id)
            .await
            .unwrap_err();
        match err {
            RunLogUploadFailure::Upload(upload_err) => {
                assert_eq!(upload_err.kind, crate::stats::RunLogUploadErrorKind::Config);
                assert!(upload_err.message.contains("未配置统计服务地址"));
            }
            other => panic!("unexpected error: {other}"),
        }
        let envelope = load_run_log_envelope_in(&dir, &run_id).unwrap();
        assert!(envelope.upload.is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
