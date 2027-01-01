#![allow(clippy::field_reassign_with_default)]

use super::*;
use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use cbc::Encryptor;
use cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyIvInit};
use des::TdesEde3;
use serde_json::json;
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

type MockHandler = Arc<
    dyn Fn(usize, RecordedRequest) -> Pin<Box<dyn Future<Output = MockReply> + Send>> + Send + Sync,
>;

#[derive(Clone, Debug)]
struct RecordedRequest {
    received_at: Instant,
}

#[derive(Clone, Debug)]
struct MockReply {
    status: u16,
    body: Value,
    date_unix_ms: Option<i64>,
}

impl MockReply {
    fn status(status: u16) -> Self {
        Self {
            status,
            body: json!({}),
            date_unix_ms: None,
        }
    }

    fn dated(date_unix_ms: i64) -> Self {
        Self {
            status: 200,
            body: json!({}),
            date_unix_ms: Some(date_unix_ms),
        }
    }

    fn business(msg: &str, result: &str) -> Self {
        let plaintext = json!({"result": result, "msg": msg}).to_string();
        Self {
            status: 200,
            body: json!({"data2": encrypt_data2(&plaintext)}),
            date_unix_ms: Some(system_now_ms()),
        }
    }
}

struct MockServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
    cancel: CancellationToken,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl MockServer {
    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests.lock().unwrap().clone()
    }
}

async fn start_mock<F, Fut>(handler: F) -> MockServer
where
    F: Fn(usize, RecordedRequest) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = MockReply> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let request_log = requests.clone();
    let counter = Arc::new(AtomicUsize::new(0));
    let cancel = CancellationToken::new();
    let cancel_loop = cancel.clone();
    let handler: MockHandler = Arc::new(move |index, request| Box::pin(handler(index, request)));

    tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                biased;
                _ = cancel_loop.cancelled() => break,
                accepted = listener.accept() => accepted,
            };
            let Ok((mut stream, _)) = accepted else {
                continue;
            };
            let handler = handler.clone();
            let request_log = request_log.clone();
            let counter = counter.clone();
            tokio::spawn(async move {
                let Some(mut request) = read_http_request(&mut stream).await else {
                    return;
                };
                let index = counter.fetch_add(1, Ordering::SeqCst) + 1;
                request.received_at = Instant::now();
                if let Ok(mut log) = request_log.lock() {
                    log.push(request.clone());
                }
                let reply = handler(index, request).await;
                let _ = write_http_response(&mut stream, reply).await;
            });
        }
    });

    MockServer {
        base_url: format!("http://{address}"),
        requests,
        cancel,
    }
}

async fn read_http_request(stream: &mut tokio::net::TcpStream) -> Option<RecordedRequest> {
    let mut buffer = Vec::with_capacity(8 * 1024);
    let header_end = loop {
        let mut chunk = [0_u8; 4096];
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = find_header_end(&buffer) {
            break position;
        }
    };

    let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next()?;
    let _ = request_line.split_whitespace().nth(1)?;
    let mut content_length = 0_usize;
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                content_length = value.trim().parse().ok()?;
            }
        }
    }

    let body_start = header_end + 4;
    while buffer.len() < body_start + content_length {
        let mut chunk = [0_u8; 4096];
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }
    let body_end = (body_start + content_length).min(buffer.len());
    let _ = &buffer[body_start..body_end];
    Some(RecordedRequest {
        received_at: Instant::now(),
    })
}

fn find_header_end(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

async fn write_http_response(
    stream: &mut tokio::net::TcpStream,
    reply: MockReply,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(&reply.body).unwrap_or_default();
    let reason = match reply.status {
        200 => "OK",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "Error",
    };
    let mut header = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        reply.status,
        reason,
        body.len()
    );
    if let Some(date_ms) = reply.date_unix_ms {
        let time = UNIX_EPOCH + Duration::from_millis(date_ms.max(0) as u64);
        header.push_str(&format!("Date: {}\r\n", httpdate::fmt_http_date(time)));
    }
    header.push_str("\r\n");
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(&body).await?;
    stream.shutdown().await
}

fn encrypt_data2(plaintext: &str) -> String {
    let private_key = parse_rsa_private_key_pem(DECRYPT_PRIVATE_KEY_PEM).unwrap();
    let public_key = RsaPublicKey::from(&private_key);
    let session_key = "AbCdEfGh12345678";
    let rsa = rsa_encrypt_with_key(&public_key, session_key).unwrap();
    assert_eq!(rsa.len(), 172);
    let key = format!("HTt0Hzsu{session_key}");
    let encrypted =
        Encryptor::<TdesEde3>::new_from_slices(key.as_bytes(), &session_key.as_bytes()[..8])
            .unwrap()
            .encrypt_padded_vec_mut::<Pkcs7>(plaintext.as_bytes());
    format!("{rsa}{}", BASE64.encode(encrypted))
}

fn credentials() -> AccountCredentials {
    AccountCredentials {
        login_name: "13800138000".to_string(),
        user_id: "user_001".to_string(),
        ses_id: "ses_xyz".to_string(),
        exchange_id: "10".to_string(),
    }
}

fn engine_for(server: &MockServer, config: EngineConfig) -> GrabEngine {
    GrabEngine::new(
        "account-a",
        credentials(),
        config,
        EngineEndpoints::with_base_url(&server.base_url),
    )
    .unwrap()
}

fn direct_schedule_config(count: usize) -> EngineConfig {
    let mut config = EngineConfig::default();
    config.wave_mode = WaveMode::Standard;
    config.run_count = count;
    config.interval_ms = 200;
    config.min_interval_ms = 150;
    config.max_in_flight = 12;
    config
}

fn collect_events(receiver: &mut mpsc::UnboundedReceiver<EngineEvent>) -> Vec<EngineEvent> {
    let mut events = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        events.push(event);
    }
    events
}

#[tokio::test]
async fn time_sync_selects_minimum_rtt_sample() {
    let server = start_mock(|index, _| async move {
        let delay_ms = match index {
            1 => 100,
            2 => 5,
            _ => 50,
        };
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        MockReply::dated(system_now_ms())
    })
    .await;
    let mut config = EngineConfig::default();
    config.time_sync.enable_edge_probing = false;
    config.time_sync.main_sample_count = 3;
    config.time_sync.sample_spacing_ms = 15;
    let engine = engine_for(&server, config.clone());
    let probe = HttpTimeProbe::new(&engine.shared);
    let result = calibrate_main(&probe, &config.time_sync, &CancellationToken::new()).await;

    assert_eq!(result.diagnostics.source, ClockSource::MinRttDate);
    assert_eq!(result.diagnostics.successful_samples, 3);
    assert!(result.diagnostics.selected_sample_rtt_ms.unwrap() < 45.0);
    assert_eq!(
        result.diagnostics.selected_sample_rtt_ms,
        result.diagnostics.min_rtt_ms
    );
}

#[tokio::test]
async fn time_review_discards_congested_sample() {
    let server = start_mock(|index, _| async move {
        let delay_ms = match index {
            1 => 4,
            2 => 1,
            3 => 2,
            _ => 90,
        };
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        MockReply::dated(system_now_ms())
    })
    .await;
    let mut config = EngineConfig::default();
    config.time_sync.enable_edge_probing = false;
    config.time_sync.main_sample_count = 3;
    config.time_sync.sample_spacing_ms = 15;
    config.time_sync.review_max_rtt_factor = 1.5;
    let engine = engine_for(&server, config.clone());
    let probe = HttpTimeProbe::new(&engine.shared);
    let main = calibrate_main(&probe, &config.time_sync, &CancellationToken::new()).await;
    let before = main.calibration.offset_ms();

    let review = review_clock(
        &main.calibration,
        &probe,
        &config.time_sync,
        &CancellationToken::new(),
    )
    .await;

    assert!(!review.updated);
    assert_eq!(review.calibration.offset_ms(), before);
    assert!(review.reason.contains("丢弃拥堵样本"));
}

#[tokio::test]
async fn json_millisecond_timestamp_takes_priority_over_http_date() {
    let simulated_offset = 2_345_i64;
    let server = start_mock(move |_, _| async move {
        MockReply {
            status: 200,
            body: json!({"server_time": system_now_ms() + simulated_offset}),
            date_unix_ms: Some(system_now_ms()),
        }
    })
    .await;
    let mut config = EngineConfig::default();
    config.time_sync.enable_edge_probing = false;
    config.time_sync.main_sample_count = 3;
    config.time_sync.sample_spacing_ms = 15;
    let engine = engine_for(&server, config.clone());
    let probe = HttpTimeProbe::new(&engine.shared);
    let result = calibrate_main(&probe, &config.time_sync, &CancellationToken::new()).await;

    assert_eq!(result.diagnostics.source, ClockSource::JsonMilliseconds);
    assert!(
        (result.calibration.offset_ms() - simulated_offset as f64).abs() < 50.0,
        "json timestamp offset was {}",
        result.calibration.offset_ms()
    );
}

#[tokio::test]
async fn review_updates_offset_when_rtt_is_normal_and_change_exceeds_threshold() {
    let simulated_offset = 1_000_i64;
    let server = start_mock(move |index, _| async move {
        let offset = if index <= 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            simulated_offset
        } else {
            simulated_offset + 600
        };
        MockReply {
            status: 200,
            body: json!({"server_time": system_now_ms() + offset}),
            date_unix_ms: Some(system_now_ms()),
        }
    })
    .await;
    let mut config = EngineConfig::default();
    config.time_sync.enable_edge_probing = false;
    config.time_sync.main_sample_count = 3;
    config.time_sync.sample_spacing_ms = 15;
    let engine = engine_for(&server, config.clone());
    let probe = HttpTimeProbe::new(&engine.shared);
    let main = calibrate_main(&probe, &config.time_sync, &CancellationToken::new()).await;
    let before = main.calibration.offset_ms();
    let review = review_clock(
        &main.calibration,
        &probe,
        &config.time_sync,
        &CancellationToken::new(),
    )
    .await;

    assert!(review.updated, "review should update: {}", review.reason);
    assert!((review.calibration.offset_ms() - before - 600.0).abs() < 50.0);
}

#[tokio::test]
async fn edge_probe_detects_http_date_second_boundary() {
    let now = system_now_ms();
    let desired_now = now - now.rem_euclid(1_000) + 700;
    let simulated_offset = desired_now - now;
    let server =
        start_mock(move |_, _| async move { MockReply::dated(system_now_ms() + simulated_offset) })
            .await;
    let mut config = EngineConfig::default();
    config.time_sync.enable_edge_probing = true;
    config.time_sync.edge_probe_interval_ms = 50;
    config.time_sync.edge_probe_duration_ms = 900;
    config.time_sync.main_sample_count = 3;
    let engine = engine_for(&server, config.clone());
    let probe = HttpTimeProbe::new(&engine.shared);
    let result = calibrate_main(&probe, &config.time_sync, &CancellationToken::new()).await;

    assert_eq!(result.diagnostics.source, ClockSource::EdgeProbe);
    assert!(result.diagnostics.edge_detected);
    assert!(
        (result.calibration.offset_ms() - simulated_offset as f64).abs() < 80.0,
        "estimated offset {}ms, expected {}ms",
        result.calibration.offset_ms(),
        simulated_offset
    );
}

#[tokio::test]
async fn edge_probe_stops_immediately_on_429_and_degrades() {
    let server = start_mock(|index, _| async move {
        if index == 1 {
            MockReply::status(429)
        } else {
            MockReply::dated(system_now_ms())
        }
    })
    .await;
    let mut config = EngineConfig::default();
    config.time_sync.enable_edge_probing = true;
    config.time_sync.edge_probe_interval_ms = 20;
    config.time_sync.edge_probe_duration_ms = 500;
    config.time_sync.main_sample_count = 3;
    config.time_sync.fallback_spacing_ms = 20;
    let engine = engine_for(&server, config.clone());
    let probe = HttpTimeProbe::new(&engine.shared);
    let result = calibrate_main(&probe, &config.time_sync, &CancellationToken::new()).await;
    let requests = server.requests();

    assert!(result.diagnostics.edge_degraded_rate_limited);
    assert_eq!(result.diagnostics.source, ClockSource::MinRttDate);
    assert!(
        requests.len() <= 4,
        "edge probing must stop at the first 429"
    );
    assert!(
        requests.len() >= 2,
        "should fall back to low-frequency samples"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn edge_probe_degrades_with_explicit_log_reason_when_no_date_jump_occurs() {
    let now = system_now_ms();
    let fixed_date_ms = now - now.rem_euclid(1_000) + 250;
    let server = start_mock(move |_, _| async move { MockReply::dated(fixed_date_ms) }).await;
    let mut config = direct_schedule_config(1);
    config.timeline = TimelineConfig {
        main_sync_start_before_ms: 900,
        review_sync_start_before_ms: 500,
        prewarm_start_before_ms: 200,
        prepare_before_ms: 100,
    };
    config.time_sync.enable_edge_probing = true;
    config.time_sync.edge_probe_interval_ms = 20;
    config.time_sync.edge_probe_duration_ms = 200;
    config.time_sync.main_sample_count = 3;
    config.time_sync.fallback_spacing_ms = 20;
    config.http_timeout_ms = 2_000;
    let engine = engine_for(&server, config);
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let target_server_ms = system_now_ms() + 1_150;

    let summary = engine.run(target_server_ms, Some(sender)).await.unwrap();
    let events = collect_events(&mut receiver);
    let log_messages: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::Log(log) => Some(log.message.clone()),
            _ => None,
        })
        .collect();

    assert_eq!(summary.planned_shots, 1);
    assert!(log_messages
        .iter()
        .any(|message| message.contains("等待进入主校准窗口")));
    assert!(log_messages
        .iter()
        .any(|message| message.contains("开始主校准采样")));
    assert!(
        log_messages
            .iter()
            .any(|message| message.contains("边沿探测降级")
                && message.contains("未捕捉到 HTTP Date 秒跳变")
                && message.contains("探测采样")),
        "expected explicit degradation log, got: {log_messages:?}"
    );
}

#[tokio::test]
async fn time_sync_falls_back_to_local_clock_when_all_probes_fail() {
    let server = start_mock(|_, _| async move { MockReply::status(503) }).await;
    let mut config = EngineConfig::default();
    config.time_sync.enable_edge_probing = true;
    config.time_sync.edge_probe_interval_ms = 10;
    config.time_sync.main_sample_count = 3;
    config.time_sync.fallback_spacing_ms = 10;
    let engine = engine_for(&server, config.clone());
    let probe = HttpTimeProbe::new(&engine.shared);
    let result = calibrate_main(&probe, &config.time_sync, &CancellationToken::new()).await;

    assert_eq!(result.diagnostics.source, ClockSource::LocalFallback);
    assert_eq!(result.calibration.source(), ClockSource::LocalFallback);
    assert_eq!(result.calibration.offset_ms(), 0.0);
    assert_eq!(result.diagnostics.successful_samples, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn slow_first_response_does_not_block_later_scheduled_shots() {
    let first_reply_at = Arc::new(Mutex::new(None::<Instant>));
    let first_reply_at_handler = first_reply_at.clone();
    let server = start_mock(move |index, _| {
        let first_reply_at = first_reply_at_handler.clone();
        async move {
            if index == 1 {
                tokio::time::sleep(Duration::from_millis(2_000)).await;
            }
            if index == 1 {
                *first_reply_at.lock().unwrap() = Some(Instant::now());
            }
            MockReply::business("系统繁忙", "1")
        }
    })
    .await;
    let config = direct_schedule_config(3);
    let engine = engine_for(&server, config.clone());
    let clock = ClockCalibration::local_fallback();
    let target_instant = Instant::now() + Duration::from_millis(120);
    let target_server_ms = clock.server_ms_at(target_instant);
    let prepared = engine.prepare_shots(3).unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();

    let summary = engine
        .execute_prepared_schedule(
            &clock,
            target_instant,
            target_server_ms,
            &prepared,
            Some(&sender),
        )
        .await;
    let requests = server.requests();

    assert_eq!(summary.sent_shots, 3);
    assert_eq!(requests.len(), 3);
    let first_gap = requests[1]
        .received_at
        .saturating_duration_since(requests[0].received_at);
    let second_gap = requests[2]
        .received_at
        .saturating_duration_since(requests[1].received_at);
    assert!(first_gap >= Duration::from_millis(150));
    assert!(second_gap >= Duration::from_millis(150));
    assert!(requests[2].received_at < first_reply_at.lock().unwrap().unwrap());
    let events = collect_events(&mut receiver);
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, EngineEvent::ShotFinished(_)))
            .count(),
        3
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn run_count_and_minimum_interval_guards_are_enforced() {
    let server = start_mock(|_, _| async move { MockReply::business("系统繁忙", "1") }).await;
    let mut config = direct_schedule_config(5);
    config.interval_ms = 10;
    config.min_interval_ms = 1;
    let engine = engine_for(&server, config.clone());
    let safe = config.safe();
    assert_eq!(safe.run_count, 5);
    assert_eq!(safe.interval_ms, 50);
    assert_eq!(safe.min_interval_ms, 50);

    let mut upper_guard = EngineConfig::default();
    upper_guard.run_count = 999;
    upper_guard.interval_ms = 1;
    upper_guard.min_interval_ms = 0;
    let upper_safe = upper_guard.safe();
    assert_eq!(upper_safe.run_count, MAX_RUN_COUNT);
    assert_eq!(upper_safe.run_count, 50);
    assert_eq!(upper_safe.interval_ms, 50);
    assert_eq!(upper_safe.min_interval_ms, 50);
    let upper_plan = build_launch_plan(&upper_safe, 0.0, 0);
    assert_eq!(upper_plan.len(), MAX_RUN_COUNT);
    for pair in upper_plan.windows(2) {
        assert!(pair[1].offset_ms - pair[0].offset_ms >= 50);
    }

    let clock = ClockCalibration::local_fallback();
    let target_instant = Instant::now() + Duration::from_millis(60);
    let target_server_ms = clock.server_ms_at(target_instant);
    let prepared = engine.prepare_shots(5).unwrap();
    let summary = engine
        .execute_prepared_schedule(&clock, target_instant, target_server_ms, &prepared, None)
        .await;
    let requests = server.requests();
    assert_eq!(summary.sent_shots, 5);
    assert_eq!(requests.len(), 5);
    for pair in requests.windows(2) {
        let gap = pair[1]
            .received_at
            .saturating_duration_since(pair[0].received_at);
        assert!(gap >= Duration::from_millis(30), "gap was {gap:?}");
    }
}

#[test]
fn optimized_wave_is_non_decreasing_for_10_and_20_shots() {
    for count in [10_usize, 20] {
        let offsets = optimized_wave_offsets(count);
        assert_eq!(offsets.len(), count);
        assert_eq!(
            &offsets[..10],
            &[-50, 50, 150, 250, 350, 450, 550, 650, 750, 850]
        );
        let gaps: Vec<i64> = offsets.windows(2).map(|pair| pair[1] - pair[0]).collect();
        for pair in gaps.windows(2) {
            assert!(
                pair[1] >= pair[0],
                "count={count} gaps must be non-decreasing: {gaps:?}"
            );
        }
        assert!(gaps.iter().all(|gap| *gap >= 100));
        if count == 20 {
            assert_eq!(
                &offsets[10..],
                &[1_100, 1_450, 1_950, 2_450, 2_950, 3_450, 3_950, 4_450, 4_950, 5_450]
            );
        }

        let mut config = direct_schedule_config(count);
        config.wave_mode = WaveMode::Optimized;
        let plan = build_launch_plan(&config.safe(), 120.0, 1_700_000_000_000);
        let plan_gaps: Vec<i64> = plan
            .windows(2)
            .map(|pair| pair[1].offset_ms - pair[0].offset_ms)
            .collect();
        for pair in plan_gaps.windows(2) {
            assert!(
                pair[1] >= pair[0],
                "count={count} launch plan gaps must be non-decreasing: {plan_gaps:?}"
            );
        }
        // Optimized wave ignores the user interval (200ms here): first 10 shots are 100ms apart.
        assert!(plan_gaps[..9].iter().all(|gap| *gap == 100));
    }
    assert_eq!(
        optimized_wave_offsets(10),
        vec![-50, 50, 150, 250, 350, 450, 550, 650, 750, 850]
    );
}

#[test]
fn wave_mode_controls_interval_with_50ms_hard_floor() {
    let mut standard = EngineConfig::default();
    standard.wave_mode = WaveMode::Standard;
    standard.run_count = 3;
    standard.interval_ms = 10;
    standard.min_interval_ms = 1;
    let plan = build_launch_plan(&standard.safe(), 0.0, 0);
    assert_eq!(
        plan.iter().map(|shot| shot.offset_ms).collect::<Vec<_>>(),
        vec![0, 50, 100]
    );

    standard.interval_ms = 200;
    standard.min_interval_ms = 200;
    let plan = build_launch_plan(&standard.safe(), 0.0, 0);
    assert_eq!(
        plan.iter().map(|shot| shot.offset_ms).collect::<Vec<_>>(),
        vec![0, 200, 400]
    );

    let mut optimized = EngineConfig::default();
    optimized.wave_mode = WaveMode::Optimized;
    optimized.run_count = 4;
    optimized.interval_ms = 900;
    optimized.min_interval_ms = 900;
    let safe = optimized.safe();
    assert_eq!(safe.report_interval_ms(), 100);
    let plan = build_launch_plan(&safe, 0.0, 0);
    assert_eq!(
        plan.iter().map(|shot| shot.offset_ms).collect::<Vec<_>>(),
        vec![-50, 50, 150, 250]
    );
}

#[test]
fn wave_mode_parse_accepts_only_standard_or_optimized() {
    assert_eq!(WaveMode::parse("standard").unwrap(), WaveMode::Standard);
    assert_eq!(WaveMode::parse(" Optimized ").unwrap(), WaveMode::Optimized);
    assert!(WaveMode::parse("fast").is_err());
    assert!(WaveMode::parse("").is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn terminal_response_cancels_remaining_scheduled_shots() {
    let server = start_mock(|index, _| async move {
        match index {
            1 => MockReply::business("系统繁忙", "1"),
            2 => MockReply::business("已抢完", "1"),
            _ => MockReply::business("兑换成功", "0"),
        }
    })
    .await;
    let mut config = EngineConfig::default();
    config.wave_mode = WaveMode::Optimized;
    config.run_count = 6;
    config.target_successes = 1;
    let engine = engine_for(&server, config);
    let clock = ClockCalibration::local_fallback();
    let target_instant = Instant::now() + Duration::from_millis(100);
    let target_server_ms = clock.server_ms_at(target_instant);
    let prepared = engine.prepare_shots(6).unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();

    let summary = engine
        .execute_prepared_schedule(
            &clock,
            target_instant,
            target_server_ms,
            &prepared,
            Some(&sender),
        )
        .await;
    let requests = server.requests();
    let events = collect_events(&mut receiver);
    let diagnostics: Vec<&ShotDiagnostic> = events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::ShotFinished(diagnostic) => Some(diagnostic),
            _ => None,
        })
        .collect();

    assert_eq!(requests.len(), 2);
    assert_eq!(summary.sent_shots, 2);
    assert_eq!(summary.cancelled_shots, 4);
    assert_eq!(summary.success_count, 0);
    assert_eq!(summary.breaker_reason, Some(TerminalReason::SoldOut));
    assert_eq!(diagnostics.len(), 6);
    assert_eq!(
        diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.outcome == ShotOutcome::CancelledBeforeSend)
            .count(),
        4
    );
    assert!(events.iter().any(|event| matches!(
        event,
        EngineEvent::CircuitOpened {
            reason: TerminalReason::SoldOut,
            ..
        }
    )));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn daily_limit_999992_trips_limit_reached_and_cancels_remaining_shots() {
    let server = start_mock(|index, _| async move {
        match index {
            1 => MockReply::business("系统繁忙", "1"),
            2 => MockReply::business("对不起，实名用户每天最多兑换1次绿色出行抵扣券", "999992"),
            _ => MockReply::business("兑换成功", "0"),
        }
    })
    .await;
    let config = direct_schedule_config(5);
    let engine = engine_for(&server, config);
    let clock = ClockCalibration::local_fallback();
    let target_instant = Instant::now() + Duration::from_millis(80);
    let target_server_ms = clock.server_ms_at(target_instant);
    let prepared = engine.prepare_shots(5).unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();

    let summary = engine
        .execute_prepared_schedule(
            &clock,
            target_instant,
            target_server_ms,
            &prepared,
            Some(&sender),
        )
        .await;
    let events = collect_events(&mut receiver);
    let diagnostics: Vec<&ShotDiagnostic> = events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::ShotFinished(diagnostic) => Some(diagnostic),
            _ => None,
        })
        .collect();

    assert_eq!(server.requests().len(), 2);
    assert_eq!(summary.sent_shots, 2);
    assert_eq!(summary.cancelled_shots, 3);
    assert_eq!(summary.breaker_reason, Some(TerminalReason::LimitReached));
    assert_eq!(
        serde_json::to_string(&TerminalReason::LimitReached).unwrap(),
        "\"limit_reached\""
    );
    let second = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.shot_index == 2)
        .unwrap();
    assert_eq!(second.business_code.as_deref(), Some("999992"));
    assert_eq!(
        second.outcome,
        ShotOutcome::Terminal {
            reason: TerminalReason::LimitReached
        }
    );
    assert!(second.circuit_breaker_tripped);
    assert!(events.iter().any(|event| matches!(
        event,
        EngineEvent::CircuitOpened {
            reason: TerminalReason::LimitReached,
            ..
        }
    )));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_successes_emit_distinct_success_events_and_request_ids() {
    let server = start_mock(|index, _| async move {
        let delay_ms = if index == 1 { 400 } else { 250 };
        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        MockReply::business("兑换成功", "0")
    })
    .await;
    let mut config = direct_schedule_config(2);
    config.target_successes = 2;
    let engine = engine_for(&server, config);
    let clock = ClockCalibration::local_fallback();
    let target_instant = Instant::now() + Duration::from_millis(50);
    let target_server_ms = clock.server_ms_at(target_instant);
    let prepared = engine.prepare_shots(2).unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();

    let summary = engine
        .execute_prepared_schedule(
            &clock,
            target_instant,
            target_server_ms,
            &prepared,
            Some(&sender),
        )
        .await;
    let events = collect_events(&mut receiver);
    let successes: Vec<&GrabSuccessEvent> = events
        .iter()
        .filter_map(|event| match event {
            EngineEvent::Success(success) => Some(success),
            _ => None,
        })
        .collect();
    let request_ids: HashSet<&str> = successes
        .iter()
        .map(|success| success.request_id.as_str())
        .collect();

    assert_eq!(summary.sent_shots, 2);
    assert_eq!(summary.success_count, 2);
    assert_eq!(successes.len(), 2);
    assert_eq!(request_ids.len(), 2);
    assert_eq!(
        summary.breaker_reason,
        Some(TerminalReason::SuccessTargetReached)
    );
    for success in &successes {
        assert_eq!(success.wave_mode, WaveMode::Standard);
        assert_eq!(success.run_count, 2);
        assert_eq!(success.interval_ms, 200);
        assert_eq!(success.advance_ms, 0);
        assert!(success.rtt_ms.is_some());
        assert!(success.shot_index >= 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn optimized_success_reports_strategy_fields_without_identity() {
    let server = start_mock(|index, _| async move {
        tokio::time::sleep(Duration::from_millis(10)).await;
        if index == 1 {
            MockReply::business("兑换成功", "0")
        } else {
            MockReply::business("系统繁忙", "1")
        }
    })
    .await;
    let mut config = EngineConfig::default();
    config.wave_mode = WaveMode::Optimized;
    config.run_count = 3;
    config.interval_ms = 900;
    config.min_interval_ms = 900;
    config.target_successes = 1;
    let engine = engine_for(&server, config);
    let clock = ClockCalibration::local_fallback();
    let target_instant = Instant::now() + Duration::from_millis(120);
    let target_server_ms = clock.server_ms_at(target_instant);
    let prepared = engine.prepare_shots(3).unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();

    let summary = engine
        .execute_prepared_schedule(
            &clock,
            target_instant,
            target_server_ms,
            &prepared,
            Some(&sender),
        )
        .await;
    let events = collect_events(&mut receiver);
    let success = events
        .iter()
        .find_map(|event| match event {
            EngineEvent::Success(success) => Some(success),
            _ => None,
        })
        .expect("expected success event");

    assert_eq!(summary.success_count, 1);
    assert_eq!(success.wave_mode, WaveMode::Optimized);
    assert_eq!(success.run_count, 3);
    assert_eq!(success.interval_ms, 100);
    assert_eq!(success.shot_index, 1);
    assert!(success.rtt_ms.is_some());
    let serialized = serde_json::to_value(success).unwrap();
    for field in [
        "wave_mode",
        "run_count",
        "interval_ms",
        "advance_ms",
        "shot_index",
        "rtt_ms",
    ] {
        assert!(serialized.get(field).is_some(), "missing field {field}");
    }
    let raw = serialized.to_string();
    for forbidden in ["13800138000", "user_001", "ses_xyz", "login_name", "user_id", "ses_id"] {
        assert!(!raw.contains(forbidden), "unexpected identity data {forbidden}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn success_breaker_aborts_stuck_in_flight_after_grace_period() {
    let server = start_mock(|index, _| async move {
        if index == 1 {
            tokio::time::sleep(Duration::from_millis(5_000)).await;
            MockReply::business("系统繁忙", "1")
        } else {
            MockReply::business("兑换成功", "0")
        }
    })
    .await;
    let mut config = EngineConfig::default();
    config.run_count = 4;
    config.target_successes = 1;
    assert_eq!(config.http_timeout_ms, 8_000);
    assert_eq!(config.inflight_grace_ms, 1_500);
    let engine = engine_for(&server, config);
    let clock = ClockCalibration::local_fallback();
    let target_instant = Instant::now() + Duration::from_millis(250);
    let target_server_ms = clock.server_ms_at(target_instant);
    let prepared = engine.prepare_shots(4).unwrap();
    let (sender, mut receiver) = mpsc::unbounded_channel();

    let started = Instant::now();
    let summary = engine
        .execute_prepared_schedule(
            &clock,
            target_instant,
            target_server_ms,
            &prepared,
            Some(&sender),
        )
        .await;
    let elapsed = started.elapsed();
    let events = collect_events(&mut receiver);

    assert_eq!(summary.sent_shots, 2);
    assert_eq!(summary.success_count, 1);
    assert_eq!(summary.cancelled_shots, 2);
    assert_eq!(
        summary.breaker_reason,
        Some(TerminalReason::SuccessTargetReached)
    );
    assert!(
        elapsed >= Duration::from_millis(1_400),
        "the grace period should be respected: {elapsed:?}"
    );
    assert!(
        elapsed < Duration::from_millis(3_200),
        "the stuck in-flight request should be aborted after the grace period: {elapsed:?}"
    );
    assert!(events.iter().any(|event| matches!(
        event,
        EngineEvent::Log(log)
            if log.message.contains("cancelled_in_flight=1")
                && log.message.contains("abort")
    )));
}

#[test]
fn terminal_business_classification_matches_required_messages() {
    assert_eq!(
        classify_business_message("兑换成功"),
        BusinessOutcome::Success
    );
    assert_eq!(
        classify_business_message("已抢完"),
        BusinessOutcome::Terminal(TerminalReason::SoldOut)
    );
    assert_eq!(
        classify_business_message("库存不足"),
        BusinessOutcome::Terminal(TerminalReason::SoldOut)
    );
    assert_eq!(
        classify_business_message("已达领取上限"),
        BusinessOutcome::Terminal(TerminalReason::ClaimLimitReached)
    );
    assert_eq!(
        classify_business_response(
            Some("999992"),
            "对不起，实名用户每天最多兑换1次绿色出行抵扣券"
        ),
        BusinessOutcome::Terminal(TerminalReason::LimitReached)
    );
    assert_eq!(
        classify_business_response(Some("999992"), "已达上限"),
        BusinessOutcome::Terminal(TerminalReason::LimitReached)
    );
    assert_eq!(
        classify_business_message("每天最多兑换1次"),
        BusinessOutcome::Terminal(TerminalReason::LimitReached)
    );
    assert_eq!(
        classify_business_message("该商品不可重复兑换"),
        BusinessOutcome::Terminal(TerminalReason::LimitReached)
    );
    assert_eq!(
        classify_business_message("您已重复兑换"),
        BusinessOutcome::Terminal(TerminalReason::LimitReached)
    );
    assert_eq!(
        serde_json::to_string(&TerminalReason::LimitReached).unwrap(),
        "\"limit_reached\""
    );
    assert_eq!(
        classify_business_message("登录失效"),
        BusinessOutcome::Terminal(TerminalReason::SessionExpired)
    );
    assert_eq!(
        classify_business_message("触发风控"),
        BusinessOutcome::Terminal(TerminalReason::RiskControlled)
    );
    assert_eq!(
        classify_business_message("活动已结束"),
        BusinessOutcome::Terminal(TerminalReason::ActivityEnded)
    );
    assert_eq!(
        classify_business_message("登录状态失效，请重新登录"),
        BusinessOutcome::Terminal(TerminalReason::SessionExpired)
    );
    assert_eq!(
        classify_business_message("活动未开始"),
        BusinessOutcome::Retryable
    );
    assert_eq!(
        classify_business_message("系统繁忙"),
        BusinessOutcome::Retryable
    );
    assert_eq!(
        classify_business_message("请求超时"),
        BusinessOutcome::Retryable
    );
}

#[test]
fn prepared_exchange_preserves_python_field_order_and_signing_keys() {
    let crypto = Arc::new(ExchangeCrypto::new().unwrap());
    let prepared = PreparedExchange::prepare(&crypto, &credentials()).unwrap();
    let payload = prepared.finish(1_700_000_000_000).unwrap();
    let object = payload.as_object().unwrap();
    let keys: Vec<&str> = object.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        vec![
            "channel",
            "app_ver_no",
            "timestamp",
            "login_name",
            "user_id",
            "ses_id",
            "exchange_id",
            "dec_key",
            "key",
            "sign",
        ]
    );
    assert_eq!(
        object.get("key").unwrap(),
        "channel,app_ver_no,timestamp,login_name,user_id,ses_id,exchange_id,dec_key"
    );
    assert_eq!(
        object.get("timestamp").unwrap().as_i64(),
        Some(1_700_000_000_000)
    );
    assert_ne!(object.get("login_name").unwrap(), "13800138000");
    assert_ne!(object.get("user_id").unwrap(), "user_001");
}
