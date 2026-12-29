use futures_util::{stream::FuturesUnordered, StreamExt};
use httpdate::parse_http_date;
use serde::Serialize;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio_util::sync::CancellationToken;

pub type ProbeFuture<'a> =
    Pin<Box<dyn Future<Output = Result<TimeProbeResponse, String>> + Send + 'a>>;

const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// A lightweight authenticated request used only for clock calibration.
pub trait TimeProbe: Send + Sync {
    fn probe(&self) -> ProbeFuture<'_>;
}

#[derive(Clone, Debug)]
pub struct TimeProbeResponse {
    pub status: u16,
    pub date_header: Option<String>,
    pub json_body: Option<Value>,
    pub started: Instant,
    pub headers_at: Instant,
    pub finished: Instant,
}

impl TimeProbeResponse {
    pub fn is_rate_limited(&self) -> bool {
        if self.status == 429 {
            return true;
        }
        let Some(body) = self.json_body.as_ref() else {
            return false;
        };
        let code_limited = body
            .get("code")
            .and_then(value_as_string)
            .is_some_and(|code| code == "429" || code.eq_ignore_ascii_case("rate_limited"));
        let message_limited = body
            .get("msg")
            .and_then(value_as_string)
            .is_some_and(|msg| msg.contains("请求过于频繁") || msg.contains("触发限流"));
        code_limited || message_limited
    }
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ClockSource {
    JsonMilliseconds,
    EdgeProbe,
    MinRttDate,
    LocalFallback,
}

#[derive(Clone, Copy, Debug)]
struct ClockAnchor {
    instant: Instant,
    system_ms: i64,
}

impl ClockAnchor {
    fn now() -> Self {
        Self {
            instant: Instant::now(),
            system_ms: system_now_ms(),
        }
    }

    fn local_ms_at(&self, instant: Instant) -> f64 {
        self.system_ms as f64 + signed_duration_ms(self.instant, instant)
    }
}

/// Maps server epoch milliseconds to a monotonic `Instant`.
///
/// Once created, this mapping never reads the system wall clock again, so a
/// background Windows NTP step cannot move the launch deadline.
#[derive(Clone, Debug)]
pub struct ClockCalibration {
    anchor: ClockAnchor,
    offset_ms: f64,
    min_rtt_ms: f64,
    source: ClockSource,
    confidence_ms: f64,
}

impl ClockCalibration {
    pub fn local_fallback() -> Self {
        Self {
            anchor: ClockAnchor::now(),
            offset_ms: 0.0,
            min_rtt_ms: 0.0,
            source: ClockSource::LocalFallback,
            confidence_ms: f64::INFINITY,
        }
    }

    fn from_anchor(
        anchor: ClockAnchor,
        offset_ms: f64,
        min_rtt_ms: f64,
        source: ClockSource,
        confidence_ms: f64,
    ) -> Self {
        Self {
            anchor,
            offset_ms,
            min_rtt_ms: min_rtt_ms.max(0.0),
            source,
            confidence_ms: confidence_ms.max(0.0),
        }
    }

    pub fn offset_ms(&self) -> f64 {
        self.offset_ms
    }

    pub fn min_rtt_ms(&self) -> f64 {
        self.min_rtt_ms
    }

    pub fn source(&self) -> ClockSource {
        self.source
    }

    pub fn confidence_ms(&self) -> f64 {
        self.confidence_ms
    }

    pub fn server_ms_at(&self, instant: Instant) -> i64 {
        (self.anchor.system_ms as f64
            + self.offset_ms
            + signed_duration_ms(self.anchor.instant, instant))
        .round() as i64
    }

    pub fn target_instant(&self, target_server_ms: i64) -> Instant {
        let anchor_server_ms = self.anchor.system_ms as f64 + self.offset_ms;
        let delta_ms = target_server_ms as f64 - anchor_server_ms;
        add_signed_ms(self.anchor.instant, delta_ms)
    }
}

#[derive(Clone, Debug)]
pub struct TimeSyncPolicy {
    pub enable_edge_probing: bool,
    pub main_sample_count: usize,
    pub sample_spacing_ms: u64,
    pub edge_probe_interval_ms: u64,
    pub edge_probe_duration_ms: u64,
    pub fallback_spacing_ms: u64,
    pub review_max_rtt_factor: f64,
    pub review_offset_threshold_ms: f64,
    pub max_consecutive_probe_failures: usize,
}

impl Default for TimeSyncPolicy {
    fn default() -> Self {
        Self {
            enable_edge_probing: true,
            main_sample_count: 4,
            sample_spacing_ms: 100,
            edge_probe_interval_ms: 60,
            edge_probe_duration_ms: 1_200,
            fallback_spacing_ms: 120,
            review_max_rtt_factor: 1.5,
            review_offset_threshold_ms: 25.0,
            max_consecutive_probe_failures: 2,
        }
    }
}

impl TimeSyncPolicy {
    fn normalized(&self) -> Self {
        Self {
            enable_edge_probing: self.enable_edge_probing,
            main_sample_count: self.main_sample_count.clamp(3, 5),
            sample_spacing_ms: self.sample_spacing_ms.clamp(10, 1_000),
            edge_probe_interval_ms: self.edge_probe_interval_ms.clamp(10, 500),
            edge_probe_duration_ms: self.edge_probe_duration_ms.clamp(100, 5_000),
            fallback_spacing_ms: self.fallback_spacing_ms.clamp(10, 2_000),
            review_max_rtt_factor: self.review_max_rtt_factor.max(1.0),
            review_offset_threshold_ms: self.review_offset_threshold_ms.max(0.0),
            max_consecutive_probe_failures: self.max_consecutive_probe_failures.max(1),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CalibrationDiagnostics {
    pub source: ClockSource,
    pub attempts: usize,
    pub successful_samples: usize,
    pub min_rtt_ms: Option<f64>,
    pub selected_sample_rtt_ms: Option<f64>,
    pub offset_ms: f64,
    pub confidence_ms: f64,
    pub edge_detected: bool,
    pub edge_probe_enabled: bool,
    pub edge_probe_attempts: usize,
    pub edge_probe_samples: usize,
    pub edge_boundary_server_ms: Option<i64>,
    pub edge_gap_ms: Option<f64>,
    pub edge_degradation_reason: Option<String>,
    pub edge_degraded_rate_limited: bool,
    pub edge_degraded_consecutive_failures: bool,
    pub cancelled: bool,
}

#[derive(Clone, Debug)]
pub struct CalibrationResult {
    pub calibration: ClockCalibration,
    pub diagnostics: CalibrationDiagnostics,
}

#[derive(Clone, Debug)]
pub struct ReviewResult {
    pub calibration: ClockCalibration,
    pub updated: bool,
    pub observed_rtt_ms: Option<f64>,
    pub observed_offset_ms: Option<f64>,
    pub reason: String,
}

#[derive(Clone, Debug)]
struct TimeSample {
    rtt_ms: f64,
    offset_ms: f64,
    resolution_ms: f64,
    date_second: Option<i64>,
    local_mid_ms: f64,
}

impl TimeSample {
    fn is_json_ms(&self) -> bool {
        self.resolution_ms < 10.0
    }

    fn source(&self) -> ClockSource {
        if self.is_json_ms() {
            ClockSource::JsonMilliseconds
        } else {
            ClockSource::MinRttDate
        }
    }
}

struct EdgeCampaign {
    samples: Vec<TimeSample>,
    attempts: usize,
    consecutive_failures_aborted: bool,
    rate_limited: bool,
    cancelled: bool,
    saw_json_ms: bool,
}

#[derive(Clone, Copy)]
struct EdgeEstimate {
    offset_ms: f64,
    confidence_ms: f64,
    boundary_server_ms: i64,
    gap_ms: f64,
}

/// One lightweight probe used only to place the later T-60s main campaign on
/// the monotonic timeline when the local wall clock is far from the server.
pub async fn bootstrap_clock(
    probe: &dyn TimeProbe,
    cancel: &CancellationToken,
) -> Option<ClockCalibration> {
    let anchor = ClockAnchor::now();
    let response = tokio::select! {
        biased;
        _ = cancel.cancelled() => return None,
        result = probe_with_budget(probe, PROBE_TIMEOUT) => result.ok()?,
    };
    if response.is_rate_limited() || !(200..300).contains(&response.status) {
        return None;
    }
    let sample = sample_from_response(&response, anchor)?;
    let confidence_ms = sample.resolution_ms / 2.0 + sample.rtt_ms / 2.0;
    Some(ClockCalibration::from_anchor(
        anchor,
        sample.offset_ms,
        sample.rtt_ms,
        sample.source(),
        confidence_ms,
    ))
}

pub async fn calibrate_main(
    probe: &dyn TimeProbe,
    policy: &TimeSyncPolicy,
    cancel: &CancellationToken,
) -> CalibrationResult {
    let policy = policy.normalized();
    let anchor = ClockAnchor::now();

    let mut attempts = 0_usize;
    let mut samples = Vec::new();
    let mut edge_estimate = None;
    let mut edge_degraded_rate_limited = false;
    let mut edge_degraded_consecutive_failures = false;
    let mut edge_probe_attempts = 0_usize;
    let mut edge_probe_samples = 0_usize;
    let mut edge_degradation_reason = None;
    let mut cancelled = false;
    let mut saw_json_ms = false;

    if policy.enable_edge_probing {
        let campaign = run_edge_campaign(probe, &policy, anchor, cancel).await;
        attempts += campaign.attempts;
        edge_probe_attempts = campaign.attempts;
        edge_probe_samples = campaign.samples.len();
        samples.extend(campaign.samples.iter().cloned());
        edge_degraded_rate_limited = campaign.rate_limited;
        edge_degraded_consecutive_failures = campaign.consecutive_failures_aborted;
        cancelled = campaign.cancelled;
        saw_json_ms = campaign.saw_json_ms;
        if cancelled {
            edge_degradation_reason = Some("任务已取消，边沿探测中止".to_string());
        } else if campaign.rate_limited {
            edge_degradation_reason =
                Some("遇到 HTTP 429/限流响应，已立即中止跨秒边沿探测".to_string());
        } else if campaign.consecutive_failures_aborted {
            edge_degradation_reason = Some(format!(
                "连续 {} 次探测异常响应，已中止跨秒边沿探测",
                policy.max_consecutive_probe_failures
            ));
        } else if !campaign.saw_json_ms {
            edge_estimate = detect_second_edge(&samples);
            if edge_estimate.is_none() {
                edge_degradation_reason = Some(format!(
                    "完成 {} 次探测（有效时间样本 {} 个）但未捕捉到 HTTP Date 秒跳变",
                    edge_probe_attempts, edge_probe_samples
                ));
            }
        }
    } else {
        edge_degradation_reason =
            Some("配置关闭 enable_edge_probing，未执行跨秒边沿探测".to_string());
    }

    let need_low_frequency = !policy.enable_edge_probing
        || saw_json_ms
        || edge_degraded_rate_limited
        || edge_degraded_consecutive_failures
        || (samples.is_empty() && !cancelled);

    if need_low_frequency && !cancelled {
        let target_samples = if policy.enable_edge_probing && !samples.is_empty() {
            policy
                .main_sample_count
                .saturating_sub(samples.iter().filter(|s| s.is_json_ms()).count().max(1))
        } else {
            policy.main_sample_count
        };
        let spacing = if policy.enable_edge_probing {
            policy.fallback_spacing_ms
        } else {
            policy.sample_spacing_ms
        };
        let low_freq = collect_low_frequency(
            probe,
            target_samples,
            spacing,
            anchor,
            cancel,
            policy.enable_edge_probing && (samples.is_empty() || edge_degraded_rate_limited),
        )
        .await;
        attempts += low_freq.0;
        cancelled |= low_freq.2;
        samples.extend(low_freq.1);
    }

    let successful_samples = samples.len();
    let min_rtt_ms = min_rtt(&samples);
    let json_samples_exist = samples.iter().any(TimeSample::is_json_ms);

    let (offset_ms, selected_rtt, source, confidence_ms) = if json_samples_exist {
        match best_sample(&samples, true) {
            Some(sample) => (
                sample.offset_ms,
                Some(sample.rtt_ms),
                ClockSource::JsonMilliseconds,
                (1.0 + sample.rtt_ms / 2.0).max(1.0),
            ),
            None => (0.0, None, ClockSource::LocalFallback, f64::INFINITY),
        }
    } else if let Some(edge) = edge_estimate {
        (
            edge.offset_ms,
            min_rtt_ms,
            ClockSource::EdgeProbe,
            edge.confidence_ms,
        )
    } else if let Some(sample) = best_sample(&samples, false) {
        (
            sample.offset_ms,
            Some(sample.rtt_ms),
            ClockSource::MinRttDate,
            (sample.resolution_ms / 2.0 + sample.rtt_ms / 2.0).max(500.0),
        )
    } else {
        (0.0, None, ClockSource::LocalFallback, f64::INFINITY)
    };

    let calibration = if source == ClockSource::LocalFallback {
        ClockCalibration {
            anchor,
            offset_ms: 0.0,
            min_rtt_ms: 0.0,
            source,
            confidence_ms: f64::INFINITY,
        }
    } else {
        ClockCalibration::from_anchor(
            anchor,
            offset_ms,
            min_rtt_ms.unwrap_or(0.0),
            source,
            confidence_ms,
        )
    };

    CalibrationResult {
        calibration,
        diagnostics: CalibrationDiagnostics {
            source,
            attempts,
            successful_samples,
            min_rtt_ms,
            selected_sample_rtt_ms: selected_rtt,
            offset_ms,
            confidence_ms,
            edge_detected: edge_estimate.is_some(),
            edge_probe_enabled: policy.enable_edge_probing,
            edge_probe_attempts,
            edge_probe_samples,
            edge_boundary_server_ms: edge_estimate.map(|edge| edge.boundary_server_ms),
            edge_gap_ms: edge_estimate.map(|edge| edge.gap_ms),
            edge_degradation_reason,
            edge_degraded_rate_limited,
            edge_degraded_consecutive_failures,
            cancelled,
        },
    }
}

pub async fn review_clock(
    current: &ClockCalibration,
    probe: &dyn TimeProbe,
    policy: &TimeSyncPolicy,
    cancel: &CancellationToken,
) -> ReviewResult {
    let policy = policy.normalized();
    let anchor = ClockAnchor::now();
    let response = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            return keep_review(current, "已取消临近复核");
        }
        result = probe_with_budget(probe, PROBE_TIMEOUT) => result,
    };
    let response = match response {
        Ok(response) => response,
        Err(error) => return keep_review(current, &format!("复核请求失败: {error}")),
    };
    if response.is_rate_limited() || !(200..300).contains(&response.status) {
        return keep_review(
            current,
            &format!("复核响应异常，保留主校准: HTTP {}", response.status),
        );
    }
    let sample = match sample_from_response(&response, anchor) {
        Some(sample) => sample,
        None => return keep_review(current, "复核响应缺少可用时间字段"),
    };

    let baseline_rtt = current.min_rtt_ms();
    if baseline_rtt > 0.0 && sample.rtt_ms >= baseline_rtt * policy.review_max_rtt_factor {
        return ReviewResult {
            calibration: current.clone(),
            updated: false,
            observed_rtt_ms: Some(sample.rtt_ms),
            observed_offset_ms: Some(sample.offset_ms),
            reason: format!(
                "复核 RTT {:.1}ms 超过 {:.1}x 基准，丢弃拥堵样本",
                sample.rtt_ms, policy.review_max_rtt_factor
            ),
        };
    }

    let current_confidence = if current.source() == ClockSource::LocalFallback {
        0.0
    } else {
        current.confidence_ms()
    };
    let uncertainty = sample.resolution_ms / 2.0 + current_confidence;
    let required_change = policy.review_offset_threshold_ms + uncertainty;
    let delta = (sample.offset_ms - current.offset_ms()).abs();
    if delta <= required_change {
        return ReviewResult {
            calibration: current.clone(),
            updated: false,
            observed_rtt_ms: Some(sample.rtt_ms),
            observed_offset_ms: Some(sample.offset_ms),
            reason: format!(
                "偏移变化 {:.1}ms 未超过含时间分辨率的不确定阈值 {:.1}ms",
                delta, required_change
            ),
        };
    }

    let min_rtt_ms = if baseline_rtt > 0.0 {
        baseline_rtt.min(sample.rtt_ms)
    } else {
        sample.rtt_ms
    };
    let updated = ClockCalibration::from_anchor(
        anchor,
        sample.offset_ms,
        min_rtt_ms,
        sample.source(),
        sample.resolution_ms / 2.0 + sample.rtt_ms / 2.0,
    );
    ReviewResult {
        calibration: updated,
        updated: true,
        observed_rtt_ms: Some(sample.rtt_ms),
        observed_offset_ms: Some(sample.offset_ms),
        reason: format!("复核偏移变化 {:.1}ms，已修正", delta),
    }
}

async fn run_edge_campaign(
    probe: &dyn TimeProbe,
    policy: &TimeSyncPolicy,
    anchor: ClockAnchor,
    cancel: &CancellationToken,
) -> EdgeCampaign {
    const MAX_IN_FLIGHT: usize = 4;
    let interval = Duration::from_millis(policy.edge_probe_interval_ms);
    let campaign_duration = Duration::from_millis(policy.edge_probe_duration_ms);
    let campaign_start = Instant::now();
    let campaign_deadline = campaign_start + campaign_duration;
    let mut next_probe_at = campaign_start;
    let mut in_flight: FuturesUnordered<ProbeFuture<'_>> = FuturesUnordered::new();
    let mut attempts = 0_usize;
    let mut consecutive_failures = 0_usize;
    let mut result = EdgeCampaign {
        samples: Vec::new(),
        attempts: 0,
        consecutive_failures_aborted: false,
        rate_limited: false,
        cancelled: false,
        saw_json_ms: false,
    };

    loop {
        let can_launch = Instant::now() < campaign_deadline && in_flight.len() < MAX_IN_FLIGHT;
        if in_flight.is_empty() {
            if !can_launch {
                break;
            }
            let wake_at = next_probe_at.min(campaign_deadline);
            if !sleep_until_or_cancel(wake_at, cancel).await {
                result.cancelled = true;
                break;
            }
            let probe_started = Instant::now();
            if probe_started >= campaign_deadline {
                break;
            }
            in_flight.push(probe.probe());
            attempts += 1;
            result.attempts = attempts;
            next_probe_at = probe_started + interval;
            continue;
        }

        let next_launch = tokio::time::sleep_until(tokio::time::Instant::from_std(next_probe_at));
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                result.cancelled = true;
                break;
            }
            finished = in_flight.next() => {
                let Some(response) = finished else {
                    break;
                };
                match response {
                    Ok(response) => {
                        if response.is_rate_limited() {
                            result.rate_limited = true;
                            break;
                        }
                        if !(200..300).contains(&response.status) {
                            consecutive_failures += 1;
                            if consecutive_failures >= policy.max_consecutive_probe_failures {
                                result.consecutive_failures_aborted = true;
                                break;
                            }
                            continue;
                        }
                        if let Some(sample) = sample_from_response(&response, anchor) {
                            consecutive_failures = 0;
                            let is_json = sample.is_json_ms();
                            result.samples.push(sample);
                            if is_json {
                                result.saw_json_ms = true;
                                break;
                            }
                        } else {
                            consecutive_failures += 1;
                            if consecutive_failures >= policy.max_consecutive_probe_failures {
                                result.consecutive_failures_aborted = true;
                                break;
                            }
                        }
                    }
                    Err(_) => {
                        consecutive_failures += 1;
                        if consecutive_failures >= policy.max_consecutive_probe_failures {
                            result.consecutive_failures_aborted = true;
                            break;
                        }
                    }
                }
            }
            _ = next_launch, if can_launch => {
                let probe_started = Instant::now();
                if probe_started >= campaign_deadline {
                    continue;
                }
                in_flight.push(probe.probe());
                attempts += 1;
                result.attempts = attempts;
                next_probe_at = probe_started + interval;
            }
            _ = tokio::time::sleep_until(tokio::time::Instant::from_std(campaign_deadline)) => {
                break;
            }
        }
    }
    result
}

async fn collect_low_frequency(
    probe: &dyn TimeProbe,
    count: usize,
    spacing_ms: u64,
    anchor: ClockAnchor,
    cancel: &CancellationToken,
    stop_on_rate_limit: bool,
) -> (usize, Vec<TimeSample>, bool) {
    let mut samples = Vec::new();
    let mut attempts = 0_usize;
    let spacing = Duration::from_millis(spacing_ms);
    for index in 0..count {
        if index > 0 {
            let next_at = Instant::now() + spacing;
            if !sleep_until_or_cancel(next_at, cancel).await {
                return (attempts, samples, true);
            }
        }
        let response = tokio::select! {
            biased;
            _ = cancel.cancelled() => return (attempts, samples, true),
            response = probe_with_budget(probe, PROBE_TIMEOUT) => response,
        };
        attempts += 1;
        let Ok(response) = response else {
            continue;
        };
        if stop_on_rate_limit && response.is_rate_limited() {
            break;
        }
        if !(200..300).contains(&response.status) {
            continue;
        }
        if let Some(sample) = sample_from_response(&response, anchor) {
            samples.push(sample);
        }
    }
    (attempts, samples, false)
}

fn sample_from_response(response: &TimeProbeResponse, anchor: ClockAnchor) -> Option<TimeSample> {
    let rtt_ms = signed_duration_ms(response.started, response.headers_at).max(0.0);
    if let Some(server_ms) = response
        .json_body
        .as_ref()
        .and_then(extract_millisecond_timestamp)
    {
        let local_ms = anchor.local_ms_at(response.finished);
        return Some(TimeSample {
            rtt_ms,
            offset_ms: server_ms - local_ms,
            resolution_ms: 1.0,
            date_second: None,
            local_mid_ms: local_ms,
        });
    }

    let date_header = response.date_header.as_deref()?;
    let system_time = parse_http_date(date_header).ok()?;
    let duration = system_time.duration_since(UNIX_EPOCH).ok()?;
    let date_second = duration.as_secs() as i64;
    let server_second_ms = date_second as f64 * 1_000.0;
    let half_rtt = (response
        .headers_at
        .saturating_duration_since(response.started))
        / 2;
    let local_mid = response.started + half_rtt;
    let local_mid_ms = anchor.local_ms_at(local_mid);
    Some(TimeSample {
        rtt_ms,
        offset_ms: server_second_ms - local_mid_ms,
        resolution_ms: 1_000.0,
        date_second: Some(date_second),
        local_mid_ms,
    })
}

fn detect_second_edge(samples: &[TimeSample]) -> Option<EdgeEstimate> {
    let mut dated: Vec<&TimeSample> = samples
        .iter()
        .filter(|sample| sample.date_second.is_some())
        .collect();
    dated.sort_by(|left, right| {
        left.local_mid_ms
            .partial_cmp(&right.local_mid_ms)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut best: Option<(f64, EdgeEstimate)> = None;

    for pair in dated.windows(2) {
        let previous = pair[0];
        let current = pair[1];
        let (Some(previous_second), Some(current_second)) =
            (previous.date_second, current.date_second)
        else {
            continue;
        };
        if current_second != previous_second + 1 {
            continue;
        }
        let gap_ms = (current.local_mid_ms - previous.local_mid_ms).max(1.0);
        let boundary_local_ms = (previous.local_mid_ms + current.local_mid_ms) / 2.0;
        let boundary_server_ms = current_second * 1_000;
        let estimate = EdgeEstimate {
            offset_ms: boundary_server_ms as f64 - boundary_local_ms,
            confidence_ms: gap_ms / 2.0,
            boundary_server_ms,
            gap_ms,
        };
        if best.as_ref().is_none_or(|(best_gap, _)| gap_ms < *best_gap) {
            best = Some((gap_ms, estimate));
        }
    }
    best.map(|(_, estimate)| estimate)
}

fn best_sample(samples: &[TimeSample], json_only: bool) -> Option<&TimeSample> {
    samples
        .iter()
        .filter(|sample| !json_only || sample.is_json_ms())
        .min_by(|left, right| {
            left.rtt_ms
                .partial_cmp(&right.rtt_ms)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
}

fn min_rtt(samples: &[TimeSample]) -> Option<f64> {
    samples
        .iter()
        .map(|sample| sample.rtt_ms)
        .filter(|rtt| rtt.is_finite())
        .fold(None, |best, rtt| {
            Some(match best {
                Some(current) if current <= rtt => current,
                _ => rtt,
            })
        })
}

fn keep_review(current: &ClockCalibration, reason: &str) -> ReviewResult {
    ReviewResult {
        calibration: current.clone(),
        updated: false,
        observed_rtt_ms: None,
        observed_offset_ms: None,
        reason: reason.to_string(),
    }
}

fn extract_millisecond_timestamp(body: &Value) -> Option<f64> {
    const KEYS: &[&str] = &[
        "server_time",
        "serverTime",
        "server_ms",
        "serverTimeMs",
        "timestamp",
    ];
    let object = body.as_object()?;
    for key in KEYS {
        if let Some(value) = object.get(*key).and_then(value_as_milliseconds) {
            return Some(value);
        }
    }
    if let Some(data) = object.get("data").and_then(Value::as_object) {
        for key in KEYS {
            if let Some(value) = data.get(*key).and_then(value_as_milliseconds) {
                return Some(value);
            }
        }
    }
    None
}

fn value_as_milliseconds(value: &Value) -> Option<f64> {
    let parsed = match value {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.parse::<f64>().ok()?,
        _ => return None,
    };
    if (1_000_000_000_000.0..10_000_000_000_000.0).contains(&parsed) {
        Some(parsed)
    } else {
        None
    }
}

fn value_as_string(value: &Value) -> Option<String> {
    match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

async fn sleep_until_or_cancel(deadline: Instant, cancel: &CancellationToken) -> bool {
    let now = Instant::now();
    if deadline <= now {
        return !cancel.is_cancelled();
    }
    tokio::select! {
        biased;
        _ = cancel.cancelled() => false,
        _ = tokio::time::sleep(deadline.saturating_duration_since(now)) => !cancel.is_cancelled(),
    }
}

fn system_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

async fn probe_with_budget(
    probe: &dyn TimeProbe,
    budget: Duration,
) -> Result<TimeProbeResponse, String> {
    match tokio::time::timeout(budget, probe.probe()).await {
        Ok(result) => result,
        Err(_) => Err(format!("对时请求超时（{}ms）", budget.as_millis())),
    }
}

fn signed_duration_ms(from: Instant, to: Instant) -> f64 {
    if to >= from {
        to.saturating_duration_since(from).as_secs_f64() * 1_000.0
    } else {
        -from.saturating_duration_since(to).as_secs_f64() * 1_000.0
    }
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
