mod time_sync;

pub use time_sync::{
    bootstrap_clock, calibrate_main, review_clock, CalibrationDiagnostics, ClockCalibration,
    ClockSource, ProbeFuture, ReviewResult, TimeProbe, TimeProbeResponse, TimeSyncPolicy,
};

use crate::constants::{
    insecure_tls_opt_in, APP_VER_NO, BASE_URL, CHANNEL, DAILY_APP_VER_NO, EP_EXCHANGE, EP_QUERY,
};
use crate::crypto::{
    build_signed_payload, decrypt_data2_with_key, des3_ecb_pkcs7_encrypt,
    parse_rsa_private_key_pem, parse_rsa_public_key_pem, prepare_rsa_sha256_signer, rand_str,
    rsa_encrypt_with_key, rsa_sha256_sign_with_key, DECRYPT_PRIVATE_KEY_PEM,
    ENCRYPTION_PUBLIC_KEY_PEM, NO_SIGN_KEYS, SIGNING_PRIVATE_KEY_PEM, SIGN_KEY_NEW,
};
use chrono::{Local, TimeZone};
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CONNECTION, CONTENT_TYPE,
    HOST, ORIGIN, REFERER, USER_AGENT,
};
use reqwest::Client;
use rsa::pkcs1v15::SigningKey;
use rsa::{RsaPrivateKey, RsaPublicKey};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::Sha256;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

pub const MAX_RUN_COUNT: usize = 50;
pub const DEFAULT_MIN_INTERVAL_MS: u64 = 50;
const DEFAULT_INTERVAL_MS: u64 = 100;
const DEFAULT_HTTP_TIMEOUT_MS: u64 = 8_000;
const DEFAULT_INFLIGHT_GRACE_MS: u64 = 1_500;
const FINALIZE_LEAD: Duration = Duration::from_millis(2);
const SPIN_WINDOW: Duration = Duration::from_millis(80);
const OPTIMIZED_WAVE_START_MS: i64 = -50;
const OPTIMIZED_DENSE_GAP_MS: i64 = 100;
const OPTIMIZED_DENSE_SHOTS: usize = 10;
const OPTIMIZED_TRANSITION_GAPS_MS: [i64; 2] = [250, 350];
const OPTIMIZED_TAIL_GAP_MS: i64 = 500;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct AccountCredentials {
    pub login_name: String,
    pub user_id: String,
    pub ses_id: String,
    pub exchange_id: String,
}

#[derive(Clone, Debug)]
pub struct EngineEndpoints {
    pub base_url: String,
    pub exchange_path: String,
    pub query_path: String,
}

impl EngineEndpoints {
    pub fn production() -> Self {
        Self {
            base_url: BASE_URL.to_string(),
            exchange_path: EP_EXCHANGE.to_string(),
            query_path: EP_QUERY.to_string(),
        }
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            exchange_path: EP_EXCHANGE.to_string(),
            query_path: EP_QUERY.to_string(),
        }
    }

    fn exchange_url(&self) -> String {
        format!(
            "{}{}",
            self.base_url.trim_end_matches('/'),
            self.exchange_path
        )
    }

    fn query_url(&self) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), self.query_path)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveMode {
    Standard,
    Optimized,
}

impl WaveMode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "standard" => Ok(Self::Standard),
            "optimized" => Ok(Self::Optimized),
            other => Err(format!(
                "波次模式无效：{other:?}，仅支持 standard / optimized"
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Optimized => "optimized",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "标准",
            Self::Optimized => "优化",
        }
    }
}

#[derive(Clone, Debug)]
pub struct TimelineConfig {
    pub main_sync_start_before_ms: u64,
    pub review_sync_start_before_ms: u64,
    pub prewarm_start_before_ms: u64,
    pub prepare_before_ms: u64,
}

impl Default for TimelineConfig {
    fn default() -> Self {
        Self {
            main_sync_start_before_ms: 60_000,
            review_sync_start_before_ms: 15_000,
            prewarm_start_before_ms: 5_000,
            prepare_before_ms: 2_000,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub wave_mode: WaveMode,
    pub run_count: usize,
    pub interval_ms: u64,
    pub min_interval_ms: u64,
    pub max_in_flight: usize,
    /// Positive values fire earlier; negative values fire later.
    pub advance_ms: i64,
    pub target_successes: usize,
    pub http_timeout_ms: u64,
    pub inflight_grace_ms: u64,
    pub time_sync: TimeSyncPolicy,
    pub timeline: TimelineConfig,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            wave_mode: WaveMode::Optimized,
            run_count: 10,
            interval_ms: DEFAULT_INTERVAL_MS,
            min_interval_ms: DEFAULT_MIN_INTERVAL_MS,
            max_in_flight: 12,
            advance_ms: 0,
            target_successes: 1,
            http_timeout_ms: DEFAULT_HTTP_TIMEOUT_MS,
            inflight_grace_ms: DEFAULT_INFLIGHT_GRACE_MS,
            time_sync: TimeSyncPolicy::default(),
            timeline: TimelineConfig::default(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SafeConfig {
    wave_mode: WaveMode,
    run_count: usize,
    interval_ms: u64,
    min_interval_ms: u64,
    max_in_flight: usize,
    advance_ms: i64,
    target_successes: usize,
    inflight_grace_ms: u64,
}

impl SafeConfig {
    /// Effective interval reported to stats: standard spacing in standard mode,
    /// or the dense-phase gap in optimized mode (the user interval is ignored).
    fn report_interval_ms(&self) -> u64 {
        match self.wave_mode {
            WaveMode::Standard => self.interval_ms,
            WaveMode::Optimized => OPTIMIZED_DENSE_GAP_MS as u64,
        }
    }
}

impl EngineConfig {
    fn safe(&self) -> SafeConfig {
        let min_interval_ms = self.min_interval_ms.max(DEFAULT_MIN_INTERVAL_MS);
        SafeConfig {
            wave_mode: self.wave_mode,
            run_count: self.run_count.clamp(1, MAX_RUN_COUNT),
            interval_ms: self.interval_ms.max(min_interval_ms),
            min_interval_ms,
            max_in_flight: self.max_in_flight.clamp(1, MAX_RUN_COUNT),
            advance_ms: self.advance_ms,
            target_successes: self.target_successes.clamp(1, MAX_RUN_COUNT),
            inflight_grace_ms: self.inflight_grace_ms.min(30_000),
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TerminalReason {
    SoldOut,
    ClaimLimitReached,
    LimitReached,
    ActivityEnded,
    SessionExpired,
    RiskControlled,
    SuccessTargetReached,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ShotOutcome {
    Success,
    Retryable,
    Terminal { reason: TerminalReason },
    NetworkError,
    ResponseParseError,
    CancelledBeforeSend,
}

#[derive(Clone, Debug, Serialize)]
pub struct ShotDiagnostic {
    pub account_id: String,
    pub request_id: String,
    pub shot_index: usize,
    pub planned_launch_unix_ms: i64,
    pub actual_launch_unix_ms: i64,
    pub estimated_server_arrival_unix_ms: Option<i64>,
    pub rtt_ms: Option<f64>,
    pub response_date: Option<String>,
    pub business_code: Option<String>,
    pub business_msg: Option<String>,
    pub outcome: ShotOutcome,
    pub circuit_breaker_tripped: bool,
    pub raw_response: Option<String>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct GrabSuccessEvent {
    pub account_id: String,
    pub request_id: String,
    pub shot_index: usize,
    pub exchange_id: String,
    pub business_code: Option<String>,
    pub business_msg: String,
    pub raw_response: String,
    pub rtt_ms: Option<f64>,
    pub wave_mode: WaveMode,
    pub run_count: usize,
    pub interval_ms: u64,
    pub advance_ms: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct EngineLog {
    pub account_id: String,
    pub level: String,
    /// Structured stage tag for run-log events (clock_sync / prewarm / prepare / shot / engine).
    pub stage: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EngineEvent {
    ShotFinished(ShotDiagnostic),
    Success(GrabSuccessEvent),
    CircuitOpened {
        account_id: String,
        reason: TerminalReason,
        message: String,
    },
    Log(EngineLog),
}

/// Structured clock telemetry from the real time-sync result (never parsed
/// from log strings). Fields are `None` when no calibration was available.
#[derive(Clone, Debug, Serialize)]
pub struct RunClockInfo {
    pub source: Option<ClockSource>,
    pub offset_ms: Option<f64>,
    pub min_rtt_ms: Option<f64>,
    pub confidence_ms: Option<f64>,
    pub probe_success_count: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct RunSummary {
    pub planned_shots: usize,
    pub sent_shots: usize,
    pub cancelled_shots: usize,
    pub success_count: usize,
    pub breaker_reason: Option<TerminalReason>,
    pub cancelled_by_caller: bool,
    pub clock: Option<RunClockInfo>,
    pub prewarm_success: Option<bool>,
    pub prewarm_error: Option<String>,
}

struct CircuitBreaker {
    tripped: AtomicBool,
    token: CancellationToken,
    reason: Mutex<Option<TerminalReason>>,
    success_count: AtomicUsize,
    target_successes: usize,
}

impl CircuitBreaker {
    fn new(token: CancellationToken, target_successes: usize) -> Self {
        Self {
            tripped: AtomicBool::new(false),
            token,
            reason: Mutex::new(None),
            success_count: AtomicUsize::new(0),
            target_successes,
        }
    }

    fn trip(&self, reason: TerminalReason) -> bool {
        if self
            .tripped
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return false;
        }
        if let Ok(mut current) = self.reason.lock() {
            *current = Some(reason);
        }
        self.token.cancel();
        true
    }

    fn record_success(&self) -> (usize, bool) {
        let count = self.success_count.fetch_add(1, Ordering::SeqCst) + 1;
        let tripped = if count >= self.target_successes {
            self.trip(TerminalReason::SuccessTargetReached)
        } else {
            false
        };
        (count, tripped)
    }

    fn reason(&self) -> Option<TerminalReason> {
        self.reason.lock().ok().and_then(|value| *value)
    }
}

struct ExchangeCrypto {
    encryption_public_key: RsaPublicKey,
    signing_key: SigningKey<Sha256>,
    decryption_private_key: RsaPrivateKey,
}

impl ExchangeCrypto {
    fn new() -> Result<Self, String> {
        Ok(Self {
            encryption_public_key: parse_rsa_public_key_pem(ENCRYPTION_PUBLIC_KEY_PEM)?,
            signing_key: prepare_rsa_sha256_signer(SIGNING_PRIVATE_KEY_PEM)?,
            decryption_private_key: parse_rsa_private_key_pem(DECRYPT_PRIVATE_KEY_PEM)?,
        })
    }
}

/// A per-shot payload whose expensive key parsing and static encryption are
/// already complete. Only the millisecond timestamp and its signature remain
/// dynamic because the timestamp is part of the signed value concatenation.
#[derive(Clone)]
struct PreparedExchange {
    crypto: Arc<ExchangeCrypto>,
    fields_after_timestamp: Vec<(String, String)>,
    signed_keys: String,
    sign_suffix: String,
}

impl PreparedExchange {
    fn prepare(
        crypto: &Arc<ExchangeCrypto>,
        credentials: &AccountCredentials,
    ) -> Result<Self, String> {
        let session_key = rand_str(24).to_uppercase();
        let dec_key = rsa_encrypt_with_key(&crypto.encryption_public_key, &session_key)?;
        let mut fields_after_timestamp = Vec::new();

        if !credentials.login_name.is_empty() {
            fields_after_timestamp.push((
                "login_name".to_string(),
                des3_ecb_pkcs7_encrypt(&session_key, &credentials.login_name)?,
            ));
        }
        if !credentials.user_id.is_empty() {
            fields_after_timestamp.push((
                "user_id".to_string(),
                des3_ecb_pkcs7_encrypt(&session_key, &credentials.user_id)?,
            ));
        }
        if !credentials.ses_id.is_empty() {
            fields_after_timestamp.push(("ses_id".to_string(), credentials.ses_id.clone()));
        }
        if !credentials.exchange_id.is_empty() {
            fields_after_timestamp
                .push(("exchange_id".to_string(), credentials.exchange_id.clone()));
        }
        fields_after_timestamp.push(("dec_key".to_string(), dec_key));

        let mut signed_key_names = vec![
            "channel".to_string(),
            "app_ver_no".to_string(),
            "timestamp".to_string(),
        ];
        let mut sign_suffix = String::new();
        for (key, value) in &fields_after_timestamp {
            signed_key_names.push(key.clone());
            sign_suffix.push_str(value);
        }

        Ok(Self {
            crypto: crypto.clone(),
            fields_after_timestamp,
            signed_keys: signed_key_names.join(","),
            sign_suffix,
        })
    }

    fn finish(&self, timestamp_ms: i64) -> Result<Value, String> {
        let timestamp = timestamp_ms.to_string();
        let string_to_sign = format!(
            "{CHANNEL}{APP_VER_NO}{timestamp}{}{SIGN_KEY_NEW}",
            self.sign_suffix
        );
        let signature = rsa_sha256_sign_with_key(&self.crypto.signing_key, &string_to_sign)?;

        let mut payload = Map::new();
        payload.insert("channel".to_string(), Value::String(CHANNEL.to_string()));
        payload.insert(
            "app_ver_no".to_string(),
            Value::String(APP_VER_NO.to_string()),
        );
        payload.insert("timestamp".to_string(), Value::Number(timestamp_ms.into()));
        for (key, value) in &self.fields_after_timestamp {
            payload.insert(key.clone(), Value::String(value.clone()));
        }
        payload.insert("key".to_string(), Value::String(self.signed_keys.clone()));
        payload.insert("sign".to_string(), Value::String(signature));
        Ok(Value::Object(payload))
    }
}

#[derive(Clone, Debug)]
struct ParsedExchangeResponse {
    code: Option<String>,
    msg: String,
    outcome: BusinessOutcome,
    raw: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BusinessOutcome {
    Success,
    Retryable,
    Terminal(TerminalReason),
}

struct Shared {
    account_id: String,
    credentials: AccountCredentials,
    config: EngineConfig,
    endpoints: EngineEndpoints,
    client: Client,
    crypto: Arc<ExchangeCrypto>,
    breaker: Arc<CircuitBreaker>,
    exchange_headers: HeaderMap,
}

/// Independent grab engine for one account. Every instance owns its own
/// `reqwest::Client` connection pool and its own cancellation token.
pub struct GrabEngine {
    shared: Arc<Shared>,
}

impl GrabEngine {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        account_id: impl Into<String>,
        credentials: AccountCredentials,
        config: EngineConfig,
        endpoints: EngineEndpoints,
    ) -> Result<Self, String> {
        let client = build_exchange_client_with_timeout(config.http_timeout_ms)?;
        let crypto = Arc::new(ExchangeCrypto::new()?);
        let token = CancellationToken::new();
        let safe = config.safe();
        let breaker = Arc::new(CircuitBreaker::new(token, safe.target_successes));
        Ok(Self {
            shared: Arc::new(Shared {
                account_id: account_id.into(),
                credentials,
                config,
                endpoints,
                client,
                crypto,
                breaker,
                exchange_headers: exchange_headers(),
            }),
        })
    }

    pub fn account_id(&self) -> &str {
        &self.shared.account_id
    }

    pub fn client(&self) -> &Client {
        &self.shared.client
    }

    pub fn cancellation_token(&self) -> CancellationToken {
        self.shared.breaker.token.clone()
    }

    pub fn breaker_reason(&self) -> Option<TerminalReason> {
        self.shared.breaker.reason()
    }

    pub fn cancel(&self) {
        self.shared.breaker.token.cancel();
    }

    fn prepare_shots(&self, count: usize) -> Result<Vec<PreparedExchange>, String> {
        (0..count)
            .map(|_| PreparedExchange::prepare(&self.shared.crypto, &self.shared.credentials))
            .collect()
    }

    /// Runs the complete high-precision timeline for a server epoch target.
    pub async fn run(
        &self,
        target_server_ms: i64,
        events: Option<mpsc::UnboundedSender<EngineEvent>>,
    ) -> Result<RunSummary, String> {
        let shared = &self.shared;
        let token = shared.breaker.token.clone();
        let config = &shared.config;
        let probe = HttpTimeProbe::new(shared);
        let mut run_clock: Option<RunClockInfo>;
        let mut probe_success_count: usize;
        let mut prewarm_success: Option<bool> = None;
        let mut prewarm_error: Option<String> = None;
        let approximate_target = approximate_instant_for_unix_ms(target_server_ms);
        let mut main_start = approximate_target
            .checked_sub(Duration::from_millis(
                config.timeline.main_sync_start_before_ms,
            ))
            .unwrap_or(approximate_target);
        if main_start > Instant::now() + Duration::from_secs(5) {
            if let Some(coarse_clock) = bootstrap_clock(&probe, &token).await {
                let coarse_target = coarse_clock.target_instant(target_server_ms);
                main_start = coarse_target
                    .checked_sub(Duration::from_millis(
                        config.timeline.main_sync_start_before_ms,
                    ))
                    .unwrap_or(coarse_target);
                emit_log_stage(
                    &events,
                    &shared.account_id,
                    "clock_sync",
                    "info",
                    &format!(
                        "启动粗校准完成 offset={:+.1}ms source={:?}，已校正主校准等待时刻",
                        coarse_clock.offset_ms(),
                        coarse_clock.source()
                    ),
                );
            }
        }

        emit_log_stage(
            &events,
            &shared.account_id,
            "timeline",
            "info",
            &format!(
                "等待进入主校准窗口（预计于 {} 开始）",
                format_local_hms_for_instant(main_start)
            ),
        );
        if !wait_until_coarse(main_start, &token).await {
            return Ok(empty_summary(shared, true));
        }

        emit_log_stage(
            &events,
            &shared.account_id,
            "clock_sync",
            "info",
            "开始主校准采样：优先毫秒时间戳，其次跨秒边沿探测/min-RTT 滤波",
        );
        let main = calibrate_main(&probe, &config.time_sync, &token).await;
        probe_success_count = main.diagnostics.successful_samples;
        run_clock = Some(clock_info_from_calibration(
            &main.calibration,
            Some(probe_success_count),
        ));
        emit_log_stage(
            &events,
            &shared.account_id,
            "clock_sync",
            if main.calibration.source() == ClockSource::LocalFallback {
                "warn"
            } else {
                "info"
            },
            &format!(
                "主校准完成 source={:?} offset={:+.1}ms min_rtt={:.1}ms confidence={:.1}ms samples={} edge_attempts={} edge_samples={}",
                main.calibration.source(),
                main.calibration.offset_ms(),
                main.calibration.min_rtt_ms(),
                main.calibration.confidence_ms(),
                main.diagnostics.successful_samples,
                main.diagnostics.edge_probe_attempts,
                main.diagnostics.edge_probe_samples
            ),
        );
        if config.time_sync.enable_edge_probing {
            if let Some(boundary_server_ms) = main.diagnostics.edge_boundary_server_ms {
                emit_log_stage(
                    &events,
                    &shared.account_id,
                    "clock_sync",
                    "info",
                    &format!(
                        "边沿探测完成：采样 {} 次，有效样本 {} 个，捕捉到 HTTP Date 秒跳变边沿 server_ms={}（UTC秒边界），采样间隔 {:.1}ms，时间分辨率不确定度 ±{:.1}ms",
                        main.diagnostics.edge_probe_attempts,
                        main.diagnostics.edge_probe_samples,
                        boundary_server_ms,
                        main.diagnostics.edge_gap_ms.unwrap_or_default(),
                        main.diagnostics.edge_gap_ms.unwrap_or_default() / 2.0
                    ),
                );
            }
            if let Some(reason) = main.diagnostics.edge_degradation_reason.as_deref() {
                emit_log_stage(
                    &events,
                    &shared.account_id,
                    "clock_sync",
                    "warn",
                    &format!(
                        "边沿探测降级：{}（探测采样 {} 次，有效样本 {} 个）",
                        reason,
                        main.diagnostics.edge_probe_attempts,
                        main.diagnostics.edge_probe_samples
                    ),
                );
            }
        } else {
            emit_log_stage(
                &events,
                &shared.account_id,
                "clock_sync",
                "info",
                "跨秒边沿探测已关闭（enable_edge_probing=false），使用低频 min-RTT 滤波",
            );
        }
        if main.calibration.source() == ClockSource::LocalFallback {
            emit_log_stage(
                &events,
                &shared.account_id,
                "clock_sync",
                "error",
                "所有服务器对时请求均失败，已显著降级为本地系统时钟",
            );
        }

        let mut clock = main.calibration;
        let mut target_instant = clock.target_instant(target_server_ms);
        let review_at = target_instant
            .checked_sub(Duration::from_millis(
                config.timeline.review_sync_start_before_ms,
            ))
            .unwrap_or(target_instant);
        if !wait_until_coarse(review_at, &token).await {
            return Ok(attach_run_meta(
                empty_summary(shared, true),
                &run_clock,
                prewarm_success,
                &prewarm_error,
            ));
        }
        let review = review_clock(&clock, &probe, &config.time_sync, &token).await;
        emit_log_stage(
            &events,
            &shared.account_id,
            "clock_sync",
            if review.updated { "info" } else { "warn" },
            &format!("临近复核：{}", review.reason),
        );
        if review.observed_rtt_ms.is_some() {
            probe_success_count = probe_success_count.saturating_add(1);
        }
        clock = review.calibration;
        run_clock = Some(clock_info_from_calibration(
            &clock,
            Some(probe_success_count),
        ));
        target_instant = clock.target_instant(target_server_ms);

        let prewarm_at = target_instant
            .checked_sub(Duration::from_millis(
                config.timeline.prewarm_start_before_ms,
            ))
            .unwrap_or(target_instant);
        if !wait_until_coarse(prewarm_at, &token).await {
            return Ok(attach_run_meta(
                empty_summary(shared, true),
                &run_clock,
                prewarm_success,
                &prewarm_error,
            ));
        }
        match warm_connection(shared, &probe).await {
            PrewarmResult::Valid => {
                prewarm_success = Some(true);
                emit_log_stage(
                    &events,
                    &shared.account_id,
                    "prewarm",
                    "info",
                    "长连接预热完成，ses_id 校验有效",
                );
            }
            PrewarmResult::SessionExpired => {
                prewarm_success = Some(false);
                prewarm_error = Some("预热校验发现 ses_id 已失效".to_string());
                let tripped = shared.breaker.trip(TerminalReason::SessionExpired);
                if tripped {
                    emit_circuit_open(
                        &events,
                        &shared.account_id,
                        TerminalReason::SessionExpired,
                        "预热校验发现 ses_id 已失效",
                    );
                }
                return Ok(attach_run_meta(
                    empty_summary(shared, false),
                    &run_clock,
                    prewarm_success,
                    &prewarm_error,
                ));
            }
            PrewarmResult::Unavailable(reason) => {
                prewarm_success = Some(false);
                prewarm_error = Some(reason.clone());
                emit_log_stage(
                    &events,
                    &shared.account_id,
                    "prewarm",
                    "warn",
                    &format!("连接预热/会话复核暂不可用，继续等待目标时刻: {reason}"),
                );
            }
        }

        let prepare_at = target_instant
            .checked_sub(Duration::from_millis(config.timeline.prepare_before_ms))
            .unwrap_or(target_instant);
        if !wait_until_coarse(prepare_at, &token).await {
            return Ok(attach_run_meta(
                empty_summary(shared, true),
                &run_clock,
                prewarm_success,
                &prewarm_error,
            ));
        }
        let prepared = self.prepare_shots(config.safe().run_count)?;
        emit_log_stage(
            &events,
            &shared.account_id,
            "prepare",
            "info",
            &format!(
                "已提前完成 {} 个请求的 RSA 预解析、3DES 加密与静态签名串组装",
                prepared.len()
            ),
        );

        let mut summary = self
            .execute_prepared_schedule(
                &clock,
                target_instant,
                target_server_ms,
                &prepared,
                events.as_ref(),
            )
            .await;
        summary.clock = run_clock;
        summary.prewarm_success = prewarm_success;
        summary.prewarm_error = prewarm_error;
        Ok(summary)
    }

    /// Executes only the prepared launch schedule with an existing monotonic
    /// calibration. This is useful for embedding and deterministic Mock tests;
    /// production callers should normally use [`GrabEngine::run`] so clock
    /// calibration, prewarm, and T-2s payload preparation also run.
    pub async fn run_schedule(
        &self,
        clock: &ClockCalibration,
        target_instant: Instant,
        target_server_ms: i64,
        events: Option<mpsc::UnboundedSender<EngineEvent>>,
    ) -> Result<RunSummary, String> {
        let prepared = self.prepare_shots(self.shared.config.safe().run_count)?;
        let mut summary = self
            .execute_prepared_schedule(
                clock,
                target_instant,
                target_server_ms,
                &prepared,
                events.as_ref(),
            )
            .await;
        summary.clock = Some(clock_info_from_calibration(clock, None));
        Ok(summary)
    }

    async fn execute_prepared_schedule(
        &self,
        clock: &ClockCalibration,
        target_instant: Instant,
        target_server_ms: i64,
        prepared: &[PreparedExchange],
        events: Option<&mpsc::UnboundedSender<EngineEvent>>,
    ) -> RunSummary {
        let shared = &self.shared;
        let safe = shared.config.safe();
        let launches = build_launch_plan(&safe, clock.min_rtt_ms(), target_server_ms);
        let semaphore = Arc::new(Semaphore::new(safe.max_in_flight));
        let sent_shots = Arc::new(AtomicU64::new(0));
        let cancelled_shots = Arc::new(AtomicU64::new(0));
        let success_count = Arc::new(AtomicU64::new(0));
        let mut tasks = JoinSet::new();

        for (position, prepared_shot) in prepared.iter().enumerate() {
            let launch = launches[position].clone();
            let prepared_shot = prepared_shot.clone();
            let scheduled_instant = add_signed_ms(target_instant, launch.offset_ms as f64);
            let shared = shared.clone();
            let clock = clock.clone();
            let semaphore = semaphore.clone();
            let sent_shots = sent_shots.clone();
            let cancelled_shots = cancelled_shots.clone();
            let success_count = success_count.clone();
            let events = events.cloned();

            tasks.spawn(async move {
                let token = shared.breaker.token.clone();
                let finalize_at = scheduled_instant
                    .checked_sub(FINALIZE_LEAD)
                    .unwrap_or(scheduled_instant);
                if !wait_until_spin(finalize_at, &token).await {
                    cancelled_shots.fetch_add(1, Ordering::Relaxed);
                    emit_skipped_shot(&events, &shared, &clock, &launch, "排班已取消，未发送");
                    return;
                }

                let mut timestamp_ms = launch.planned_server_ms;
                let mut body = match prepared_shot.finish(timestamp_ms) {
                    Ok(payload) => match serde_json::to_vec(&payload) {
                        Ok(body) => body,
                        Err(error) => {
                            emit_skipped_shot(
                                &events,
                                &shared,
                                &clock,
                                &launch,
                                &format!("请求序列化失败: {error}"),
                            );
                            return;
                        }
                    },
                    Err(error) => {
                        emit_skipped_shot(
                            &events,
                            &shared,
                            &clock,
                            &launch,
                            &format!("请求签名失败: {error}"),
                        );
                        return;
                    }
                };

                if !wait_until_spin(scheduled_instant, &token).await {
                    cancelled_shots.fetch_add(1, Ordering::Relaxed);
                    emit_skipped_shot(&events, &shared, &clock, &launch, "排班已取消，未发送");
                    return;
                }

                let permit = match semaphore.clone().try_acquire_owned() {
                    Ok(permit) => permit,
                    Err(_) => {
                        emit_log_stage(
                            &events,
                            &shared.account_id,
                            "shot",
                            "warn",
                            &format!(
                                "第 {} 枪达到并发上限 {}，进入非阻塞排班等待",
                                launch.shot_index, safe.max_in_flight
                            ),
                        );
                        tokio::select! {
                            biased;
                            _ = token.cancelled() => {
                                cancelled_shots.fetch_add(1, Ordering::Relaxed);
                                emit_skipped_shot(
                                    &events,
                                    &shared,
                                    &clock,
                                    &launch,
                                    "等待并发许可时熔断/取消",
                                );
                                return;
                            }
                            permit = semaphore.clone().acquire_owned() => match permit {
                                Ok(permit) => permit,
                                Err(_) => return,
                            },
                        }
                    }
                };

                if token.is_cancelled() {
                    cancelled_shots.fetch_add(1, Ordering::Relaxed);
                    emit_skipped_shot(&events, &shared, &clock, &launch, "排班已取消，未发送");
                    return;
                }

                let now_instant = Instant::now();
                let now_server_ms = clock.server_ms_at(now_instant);
                if now_server_ms > timestamp_ms + 1 {
                    timestamp_ms = now_server_ms;
                    let payload = match prepared_shot.finish(timestamp_ms) {
                        Ok(payload) => payload,
                        Err(error) => {
                            emit_skipped_shot(
                                &events,
                                &shared,
                                &clock,
                                &launch,
                                &format!("延迟后重新签名失败: {error}"),
                            );
                            return;
                        }
                    };
                    body = match serde_json::to_vec(&payload) {
                        Ok(body) => body,
                        Err(error) => {
                            emit_skipped_shot(
                                &events,
                                &shared,
                                &clock,
                                &launch,
                                &format!("延迟后重新序列化失败: {error}"),
                            );
                            return;
                        }
                    };
                }

                let request = shared
                    .client
                    .post(shared.endpoints.exchange_url())
                    .headers(shared.exchange_headers.clone())
                    .body(body);
                let send_started = Instant::now();
                let actual_launch_ms = clock.server_ms_at(send_started);
                sent_shots.fetch_add(1, Ordering::Relaxed);
                let response = request.send().await;
                let headers_at = Instant::now();
                shared
                    .process_response(
                        response,
                        &clock,
                        &launch,
                        actual_launch_ms,
                        send_started,
                        headers_at,
                        &events,
                        &success_count,
                    )
                    .await;
                drop(permit);
            });
        }

        let event_sender = events.cloned();
        let breaker_token = shared.breaker.token.clone();
        let grace = Duration::from_millis(safe.inflight_grace_ms);
        let timed_out = {
            let drain = async { while tasks.join_next().await.is_some() {} };
            tokio::pin!(drain);
            tokio::select! {
                biased;
                _ = &mut drain => false,
                _ = wait_for_cancellation_grace(&breaker_token, grace) => true,
            }
        };
        if timed_out {
            let aborted = tasks.len();
            if aborted > 0 {
                emit_log_stage(
                    &event_sender,
                    &shared.account_id,
                    "engine",
                    "warn",
                    &format!(
                        "熔断/取消后宽限期 {}ms 已到，cancelled_in_flight={}，已 abort 剩余在途请求并结束本次运行",
                        safe.inflight_grace_ms, aborted
                    ),
                );
                tasks.abort_all();
                while tasks.join_next().await.is_some() {}
            }
        }

        RunSummary {
            planned_shots: prepared.len(),
            sent_shots: sent_shots.load(Ordering::Relaxed) as usize,
            cancelled_shots: cancelled_shots.load(Ordering::Relaxed) as usize,
            success_count: success_count.load(Ordering::Relaxed) as usize,
            breaker_reason: shared.breaker.reason(),
            cancelled_by_caller: shared.breaker.token.is_cancelled()
                && shared.breaker.reason().is_none(),
            clock: None,
            prewarm_success: None,
            prewarm_error: None,
        }
    }
}

struct LaunchSpec {
    shot_index: usize,
    request_id: String,
    offset_ms: i64,
    planned_server_ms: i64,
}

impl Clone for LaunchSpec {
    fn clone(&self) -> Self {
        Self {
            shot_index: self.shot_index,
            request_id: self.request_id.clone(),
            offset_ms: self.offset_ms,
            planned_server_ms: self.planned_server_ms,
        }
    }
}

fn build_launch_plan(
    config: &SafeConfig,
    min_rtt_ms: f64,
    target_server_ms: i64,
) -> Vec<LaunchSpec> {
    let mut offsets = match config.wave_mode {
        WaveMode::Standard => (0..config.run_count)
            .map(|index| index as i64 * config.interval_ms as i64)
            .collect::<Vec<_>>(),
        WaveMode::Optimized => optimized_wave_offsets(config.run_count),
    };
    let min_gap_ms = match config.wave_mode {
        // Standard mode uses the user interval (already clamped to the 50ms floor).
        WaveMode::Standard => config.min_interval_ms as i64,
        // Optimized mode never stretches the wave by the user interval; only the hard 50ms floor applies.
        WaveMode::Optimized => DEFAULT_MIN_INTERVAL_MS as i64,
    };
    enforce_min_interval(&mut offsets, min_gap_ms);

    let compensation_ms = -((min_rtt_ms.max(0.0) / 2.0).round() as i64) - config.advance_ms;
    offsets
        .into_iter()
        .enumerate()
        .map(|(index, offset)| LaunchSpec {
            shot_index: index + 1,
            request_id: new_request_id(),
            offset_ms: offset + compensation_ms,
            planned_server_ms: target_server_ms + offset + compensation_ms,
        })
        .collect()
}

fn optimized_wave_offsets(count: usize) -> Vec<i64> {
    let start_offset_ms = OPTIMIZED_WAVE_START_MS;
    if count == 0 {
        return Vec::new();
    }

    let mut offsets = Vec::with_capacity(count);
    offsets.push(start_offset_ms);
    for _ in 1..count.min(OPTIMIZED_DENSE_SHOTS) {
        offsets.push(offsets.last().copied().unwrap_or(start_offset_ms) + OPTIMIZED_DENSE_GAP_MS);
    }
    for gap in OPTIMIZED_TRANSITION_GAPS_MS {
        if offsets.len() >= count {
            break;
        }
        offsets.push(offsets.last().copied().unwrap_or(start_offset_ms) + gap);
    }
    while offsets.len() < count {
        offsets.push(offsets.last().copied().unwrap_or(start_offset_ms) + OPTIMIZED_TAIL_GAP_MS);
    }
    offsets
}

fn enforce_min_interval(offsets: &mut [i64], min_interval_ms: i64) {
    for index in 1..offsets.len() {
        let minimum = offsets[index - 1] + min_interval_ms;
        if offsets[index] < minimum {
            offsets[index] = minimum;
        }
    }
}

impl Shared {
    #[allow(clippy::too_many_arguments)]
    async fn process_response(
        &self,
        response: Result<reqwest::Response, reqwest::Error>,
        clock: &ClockCalibration,
        launch: &LaunchSpec,
        actual_launch_ms: i64,
        send_started: Instant,
        headers_at: Instant,
        events: &Option<mpsc::UnboundedSender<EngineEvent>>,
        success_count: &Arc<AtomicU64>,
    ) {
        let estimated_arrival = actual_launch_ms + (clock.min_rtt_ms() / 2.0).round() as i64;
        let rtt_ms = headers_at
            .saturating_duration_since(send_started)
            .as_secs_f64()
            * 1_000.0;
        let mut diagnostic = ShotDiagnostic {
            account_id: self.account_id.clone(),
            request_id: launch.request_id.clone(),
            shot_index: launch.shot_index,
            planned_launch_unix_ms: launch.planned_server_ms,
            actual_launch_unix_ms: actual_launch_ms,
            estimated_server_arrival_unix_ms: Some(estimated_arrival),
            rtt_ms: Some(rtt_ms),
            response_date: None,
            business_code: None,
            business_msg: None,
            outcome: ShotOutcome::Retryable,
            circuit_breaker_tripped: false,
            raw_response: None,
            error: None,
        };

        let response = match response {
            Ok(response) => response,
            Err(error) => {
                diagnostic.outcome = ShotOutcome::NetworkError;
                diagnostic.error = Some(error.to_string());
                emit_shot(events, &diagnostic);
                emit_log_stage(
                    events,
                    &self.account_id,
                    "shot",
                    "warn",
                    &format!(
                        "第 {} 枪网络失败 request_id={} error={}",
                        launch.shot_index, launch.request_id, error
                    ),
                );
                return;
            }
        };

        let status = response.status();
        diagnostic.response_date = response
            .headers()
            .get(reqwest::header::DATE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let body_bytes = response.bytes().await;
        let body_json = body_bytes
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());

        if !status.is_success() {
            let code = status.as_u16();
            let (outcome, reason) = match code {
                401 => (
                    ShotOutcome::Terminal {
                        reason: TerminalReason::SessionExpired,
                    },
                    Some(TerminalReason::SessionExpired),
                ),
                403 | 429 => (
                    ShotOutcome::Terminal {
                        reason: TerminalReason::RiskControlled,
                    },
                    Some(TerminalReason::RiskControlled),
                ),
                _ => (ShotOutcome::Retryable, None),
            };
            diagnostic.outcome = outcome;
            diagnostic.error = Some(format!("HTTP {code}"));
            if let Some(reason) = reason {
                diagnostic.circuit_breaker_tripped = self.breaker.trip(reason);
                if diagnostic.circuit_breaker_tripped {
                    emit_circuit_open(
                        events,
                        &self.account_id,
                        reason,
                        &format!("HTTP {code} 触发账号级熔断"),
                    );
                }
            }
            emit_shot(events, &diagnostic);
            return;
        }

        let outer = match body_json {
            Some(value) => value,
            None => {
                diagnostic.outcome = ShotOutcome::ResponseParseError;
                diagnostic.error = Some("响应 JSON 解析失败".to_string());
                emit_shot(events, &diagnostic);
                return;
            }
        };
        let data2 = match outer.get("data2").and_then(Value::as_str) {
            Some(data2) => data2,
            None => {
                diagnostic.outcome = ShotOutcome::ResponseParseError;
                diagnostic.error = Some("响应中没有 data2 字段".to_string());
                emit_shot(events, &diagnostic);
                return;
            }
        };
        let decrypted = match decrypt_data2_with_key(&self.crypto.decryption_private_key, data2) {
            Ok(decrypted) => decrypted,
            Err(error) => {
                diagnostic.outcome = ShotOutcome::ResponseParseError;
                diagnostic.error = Some(format!("解密失败: {error}"));
                emit_shot(events, &diagnostic);
                return;
            }
        };
        diagnostic.raw_response = Some(decrypted.clone());
        let parsed = parse_exchange_response(&decrypted);
        diagnostic.business_code = parsed.code.clone();
        diagnostic.business_msg = Some(parsed.msg.clone());

        match parsed.outcome {
            BusinessOutcome::Success => {
                let (_, tripped_target) = self.breaker.record_success();
                diagnostic.outcome = ShotOutcome::Success;
                diagnostic.circuit_breaker_tripped = tripped_target;
                success_count.fetch_add(1, Ordering::Relaxed);

                let safe = self.config.safe();
                let success = GrabSuccessEvent {
                    account_id: self.account_id.clone(),
                    request_id: launch.request_id.clone(),
                    shot_index: launch.shot_index,
                    exchange_id: self.credentials.exchange_id.clone(),
                    business_code: parsed.code.clone(),
                    business_msg: parsed.msg.clone(),
                    raw_response: parsed.raw.clone(),
                    rtt_ms: Some(rtt_ms),
                    wave_mode: safe.wave_mode,
                    run_count: safe.run_count,
                    interval_ms: safe.report_interval_ms(),
                    advance_ms: safe.advance_ms,
                };
                if let Some(sender) = events {
                    let _ = sender.send(EngineEvent::Success(success));
                }
                if tripped_target {
                    emit_circuit_open(
                        events,
                        &self.account_id,
                        TerminalReason::SuccessTargetReached,
                        "达到目标成功数，取消其余未发射排班",
                    );
                }
            }
            BusinessOutcome::Terminal(reason) => {
                diagnostic.outcome = ShotOutcome::Terminal { reason };
                diagnostic.circuit_breaker_tripped = self.breaker.trip(reason);
                if diagnostic.circuit_breaker_tripped {
                    emit_circuit_open(
                        events,
                        &self.account_id,
                        reason,
                        &format!("业务终态触发熔断: {}", parsed.msg),
                    );
                }
            }
            BusinessOutcome::Retryable => {
                diagnostic.outcome = ShotOutcome::Retryable;
            }
        }

        emit_shot(events, &diagnostic);
        emit_log_stage(
            events,
            &self.account_id,
            "shot",
            if parsed.outcome == BusinessOutcome::Success {
                "info"
            } else {
                "warn"
            },
            &format!(
                "第 {} 枪完成 request_id={} rtt={:.1}ms msg={}",
                launch.shot_index, launch.request_id, rtt_ms, parsed.msg
            ),
        );
    }
}

struct HttpTimeProbe<'a> {
    shared: &'a Shared,
}

impl<'a> HttpTimeProbe<'a> {
    fn new(shared: &'a Shared) -> Self {
        Self { shared }
    }

    async fn request(&self) -> Result<TimeProbeResponse, String> {
        let fields = vec![
            ("channel", Value::String(CHANNEL.to_string())),
            ("app_ver_no", Value::String(DAILY_APP_VER_NO.to_string())),
            ("timestamp", Value::Number(system_now_ms().into())),
            (
                "login_name",
                Value::String(self.shared.credentials.login_name.clone()),
            ),
            (
                "ses_id",
                Value::String(self.shared.credentials.ses_id.clone()),
            ),
        ];
        let payload = build_signed_payload(fields, &["login_name"], NO_SIGN_KEYS)?;
        let started = Instant::now();
        let response = self
            .shared
            .client
            .post(self.shared.endpoints.query_url())
            .headers(exchange_headers())
            .json(&payload)
            .send()
            .await
            .map_err(|error| format!("对时请求失败: {error}"))?;
        let headers_at = Instant::now();
        let status = response.status().as_u16();
        let date_header = response
            .headers()
            .get(reqwest::header::DATE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let json_body = response.json::<Value>().await.ok();
        let finished = Instant::now();
        Ok(TimeProbeResponse {
            status,
            date_header,
            json_body,
            started,
            headers_at,
            finished,
        })
    }
}

impl TimeProbe for HttpTimeProbe<'_> {
    fn probe(&self) -> ProbeFuture<'_> {
        Box::pin(async move { self.request().await })
    }
}

enum PrewarmResult {
    Valid,
    SessionExpired,
    Unavailable(String),
}

async fn warm_connection(shared: &Shared, probe: &HttpTimeProbe<'_>) -> PrewarmResult {
    let response = match probe.request().await {
        Ok(response) => response,
        Err(error) => return PrewarmResult::Unavailable(error),
    };
    if !(200..300).contains(&response.status) {
        return PrewarmResult::Unavailable(format!("HTTP {}", response.status));
    }
    let Some(data2) = response
        .json_body
        .as_ref()
        .and_then(|body| body.get("data2"))
        .and_then(Value::as_str)
    else {
        return PrewarmResult::Unavailable("鉴权查询响应没有 data2".to_string());
    };
    let decrypted = match decrypt_data2_with_key(&shared.crypto.decryption_private_key, data2) {
        Ok(decrypted) => decrypted,
        Err(error) => return PrewarmResult::Unavailable(format!("鉴权响应解密失败: {error}")),
    };
    let Ok(value) = serde_json::from_str::<Value>(&decrypted) else {
        return PrewarmResult::Unavailable("鉴权响应 JSON 解析失败".to_string());
    };
    let code = value.get("result").map(python_string).unwrap_or_default();
    if code == "0" {
        PrewarmResult::Valid
    } else {
        PrewarmResult::SessionExpired
    }
}

fn parse_exchange_response(raw: &str) -> ParsedExchangeResponse {
    let Ok(value) = serde_json::from_str::<Value>(raw) else {
        return ParsedExchangeResponse {
            code: None,
            msg: String::new(),
            outcome: BusinessOutcome::Retryable,
            raw: raw.to_string(),
        };
    };
    let (code, msg) = extract_business_fields(&value);
    let outcome = classify_business_response(code.as_deref(), &msg);
    ParsedExchangeResponse {
        code,
        msg,
        outcome,
        raw: raw.to_string(),
    }
}

fn extract_business_fields(value: &Value) -> (Option<String>, String) {
    let Some(object) = value.as_object() else {
        return (None, String::new());
    };
    let mut code = object
        .get("result")
        .map(python_string)
        .filter(|s| !s.is_empty());
    let mut msg = object
        .get("msg")
        .filter(|value| python_truthy(value))
        .map(python_string)
        .unwrap_or_default();
    if msg.is_empty() {
        if let Some(Value::String(inner)) = object.get("data2") {
            if let Ok(Value::Object(inner_object)) = serde_json::from_str::<Value>(inner) {
                if code.is_none() {
                    code = inner_object
                        .get("result")
                        .map(python_string)
                        .filter(|s| !s.is_empty());
                }
                if let Some(inner_msg) =
                    inner_object.get("msg").filter(|value| python_truthy(value))
                {
                    msg = python_string(inner_msg);
                }
            }
        }
    }
    (code, msg)
}

#[cfg(test)]
fn classify_business_message(msg: &str) -> BusinessOutcome {
    classify_business_response(None, msg)
}

fn classify_business_response(code: Option<&str>, msg: &str) -> BusinessOutcome {
    if msg == "兑换成功" {
        return BusinessOutcome::Success;
    }
    if msg.contains("已抢完")
        || msg.contains("抢光")
        || msg.contains("库存不足")
        || msg == "手慢啦，优惠券被抢光了"
    {
        return BusinessOutcome::Terminal(TerminalReason::SoldOut);
    }
    if msg.contains("最多兑换")
        || msg.contains("每天最多")
        || msg.contains("不可重复")
        || msg.contains("重复兑换")
    {
        return BusinessOutcome::Terminal(TerminalReason::LimitReached);
    }
    if msg.contains("领取上限") || msg.contains("已达上限") {
        let reason = if code == Some("999992") {
            TerminalReason::LimitReached
        } else {
            TerminalReason::ClaimLimitReached
        };
        return BusinessOutcome::Terminal(reason);
    }
    if msg.contains("活动已结束") || msg.contains("活动结束") {
        return BusinessOutcome::Terminal(TerminalReason::ActivityEnded);
    }
    if msg.contains("登录失效")
        || msg.contains("登录已失效")
        || msg.contains("登录状态失效")
        || msg.contains("登录过期")
        || msg.contains("登录已过期")
        || msg.contains("未登录")
        || msg.contains("重新登录")
        || msg.contains("会话已失效")
        || msg.contains("会话失效")
        || msg.contains("会话过期")
        || msg.contains("ses_id已失效")
        || msg.contains("ses_id失效")
    {
        return BusinessOutcome::Terminal(TerminalReason::SessionExpired);
    }
    if msg.contains("风控")
        || msg.contains("操作频繁")
        || msg.contains("请求频繁")
        || msg.contains("异常操作")
        || msg.contains("账号异常")
    {
        return BusinessOutcome::Terminal(TerminalReason::RiskControlled);
    }
    BusinessOutcome::Retryable
}

fn python_string(value: &Value) -> String {
    match value {
        Value::Null => "None".to_string(),
        Value::Bool(true) => "True".to_string(),
        Value::Bool(false) => "False".to_string(),
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Array(_) | Value::Object(_) => value.to_string(),
    }
}

fn python_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

pub fn build_exchange_client() -> Result<Client, String> {
    build_exchange_client_with_timeout(DEFAULT_HTTP_TIMEOUT_MS)
}

fn build_exchange_client_with_timeout(timeout_ms: u64) -> Result<Client, String> {
    let mut builder = Client::builder()
        .http1_only()
        .tcp_nodelay(true)
        .pool_idle_timeout(Duration::from_secs(90))
        .pool_max_idle_per_host(32)
        .gzip(true)
        .deflate(true)
        .timeout(Duration::from_millis(timeout_ms.max(1)))
        .connect_timeout(Duration::from_secs(8));
    if insecure_tls_opt_in() {
        builder = builder.danger_accept_invalid_certs(true);
    }
    builder
        .build()
        .map_err(|error| format!("初始化抢券 HTTP 客户端失败: {error}"))
}

fn exchange_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(HOST, HeaderValue::from_static("app.hzgh.org.cn"));
    headers.insert(CONNECTION, HeaderValue::from_static("keep-alive"));
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/json, text/plain, */*"),
    );
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static(
            "Mozilla/5.0 (Linux; Android 9; SKW-A0 Build/PQ3A.190705.08061357; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/91.0.4472.114 Mobile Safari/537.36;unionApp;HZGH",
        ),
    );
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/json;charset=UTF-8"),
    );
    headers.insert(
        ORIGIN,
        HeaderValue::from_static("https://app.hzgh.org.cn:8123"),
    );
    headers.insert(
        "X-Requested-With",
        HeaderValue::from_static("com.zjte.hanggongefamily"),
    );
    headers.insert(
        REFERER,
        HeaderValue::from_static("https://app.hzgh.org.cn:8123/"),
    );
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, deflate"));
    headers.insert(
        ACCEPT_LANGUAGE,
        HeaderValue::from_static("zh-CN,zh;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    headers
}

async fn wait_until_spin(deadline: Instant, token: &CancellationToken) -> bool {
    loop {
        if token.is_cancelled() {
            return false;
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let remaining = deadline.saturating_duration_since(now);
        if remaining > SPIN_WINDOW {
            let sleep_for = remaining - SPIN_WINDOW;
            tokio::select! {
                biased;
                _ = token.cancelled() => return false,
                _ = tokio::time::sleep(sleep_for) => {}
            }
        } else {
            while Instant::now() < deadline {
                if token.is_cancelled() {
                    return false;
                }
                std::hint::spin_loop();
            }
            return true;
        }
    }
}

async fn wait_until_coarse(deadline: Instant, token: &CancellationToken) -> bool {
    let now = Instant::now();
    if deadline <= now {
        return !token.is_cancelled();
    }
    tokio::select! {
        biased;
        _ = token.cancelled() => false,
        _ = tokio::time::sleep(deadline.saturating_duration_since(now)) => !token.is_cancelled(),
    }
}

async fn wait_for_cancellation_grace(token: &CancellationToken, grace: Duration) {
    token.cancelled().await;
    tokio::time::sleep(grace).await;
}

fn format_local_hms_for_instant(instant: Instant) -> String {
    let now_instant = Instant::now();
    let now_unix_ms = system_now_ms();
    let target_unix_ms = if instant >= now_instant {
        now_unix_ms + instant.saturating_duration_since(now_instant).as_millis() as i64
    } else {
        now_unix_ms - now_instant.saturating_duration_since(instant).as_millis() as i64
    };
    Local
        .timestamp_millis_opt(target_unix_ms)
        .single()
        .map(|value| value.format("%H:%M:%S").to_string())
        .unwrap_or_else(|| "--:--:--".to_string())
}

fn approximate_instant_for_unix_ms(target_unix_ms: i64) -> Instant {
    let delta_ms = target_unix_ms - system_now_ms();
    add_signed_ms(Instant::now(), delta_ms as f64)
}

fn add_signed_ms(instant: Instant, delta_ms: f64) -> Instant {
    if delta_ms >= 0.0 {
        instant
            .checked_add(Duration::from_secs_f64(delta_ms / 1_000.0))
            .unwrap_or(instant)
    } else {
        instant
            .checked_sub(Duration::from_secs_f64((-delta_ms) / 1_000.0))
            .unwrap_or(instant)
    }
}

fn emit_skipped_shot(
    events: &Option<mpsc::UnboundedSender<EngineEvent>>,
    shared: &Shared,
    clock: &ClockCalibration,
    launch: &LaunchSpec,
    reason: &str,
) {
    emit_shot(
        events,
        &ShotDiagnostic {
            account_id: shared.account_id.clone(),
            request_id: launch.request_id.clone(),
            shot_index: launch.shot_index,
            planned_launch_unix_ms: launch.planned_server_ms,
            actual_launch_unix_ms: clock.server_ms_at(Instant::now()),
            estimated_server_arrival_unix_ms: None,
            rtt_ms: None,
            response_date: None,
            business_code: None,
            business_msg: None,
            outcome: ShotOutcome::CancelledBeforeSend,
            circuit_breaker_tripped: false,
            raw_response: None,
            error: Some(reason.to_string()),
        },
    );
}

fn emit_shot(events: &Option<mpsc::UnboundedSender<EngineEvent>>, diagnostic: &ShotDiagnostic) {
    if let Some(sender) = events {
        let _ = sender.send(EngineEvent::ShotFinished(diagnostic.clone()));
    }
}

fn emit_log_stage(
    events: &Option<mpsc::UnboundedSender<EngineEvent>>,
    account_id: &str,
    stage: &str,
    level: &str,
    message: &str,
) {
    if let Some(sender) = events {
        let _ = sender.send(EngineEvent::Log(EngineLog {
            account_id: account_id.to_string(),
            level: level.to_string(),
            stage: stage.to_string(),
            message: message.to_string(),
        }));
    }
}

fn emit_circuit_open(
    events: &Option<mpsc::UnboundedSender<EngineEvent>>,
    account_id: &str,
    reason: TerminalReason,
    message: &str,
) {
    if let Some(sender) = events {
        let _ = sender.send(EngineEvent::CircuitOpened {
            account_id: account_id.to_string(),
            reason,
            message: message.to_string(),
        });
    }
}

fn empty_summary(shared: &Shared, cancelled_by_caller: bool) -> RunSummary {
    RunSummary {
        planned_shots: 0,
        sent_shots: 0,
        cancelled_shots: 0,
        success_count: 0,
        breaker_reason: shared.breaker.reason(),
        cancelled_by_caller,
        clock: None,
        prewarm_success: None,
        prewarm_error: None,
    }
}

/// Converts a real `ClockCalibration` into structured run-log telemetry.
/// Unknown / non-finite values stay `None` instead of fake zeroes.
fn clock_info_from_calibration(
    clock: &ClockCalibration,
    probe_success_count: Option<usize>,
) -> RunClockInfo {
    let fallback = clock.source() == ClockSource::LocalFallback;
    let confidence = clock.confidence_ms();
    RunClockInfo {
        source: Some(clock.source()),
        offset_ms: if fallback {
            None
        } else {
            Some(clock.offset_ms())
        },
        min_rtt_ms: if fallback {
            None
        } else {
            Some(clock.min_rtt_ms())
        },
        confidence_ms: if confidence.is_finite() {
            Some(confidence)
        } else {
            None
        },
        probe_success_count,
    }
}

fn attach_run_meta(
    mut summary: RunSummary,
    clock: &Option<RunClockInfo>,
    prewarm_success: Option<bool>,
    prewarm_error: &Option<String>,
) -> RunSummary {
    summary.clock = clock.clone();
    summary.prewarm_success = prewarm_success;
    summary.prewarm_error = prewarm_error.clone();
    summary
}

fn new_request_id() -> String {
    let simple = Uuid::new_v4().simple().to_string();
    format!("g-{}-{}", system_now_ms(), &simple[..16])
}

fn system_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[cfg(test)]
mod tests;
