use chrono::{Local, NaiveDateTime, SecondsFormat, TimeZone};
use reqwest::Client;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Mutex, RwLock};

use crate::api::{
    daily_task_comment, daily_task_login, daily_task_query, daily_task_signin, format_result_text,
    is_step_ok,
};
use crate::config::{get_next_run_time, save_config, AppConfig};
use crate::constants::CURRENT_VERSION;
use crate::engine::{
    AccountCredentials, EngineConfig, EngineEndpoints, EngineEvent, GrabEngine, WaveMode,
    DEFAULT_MIN_INTERVAL_MS, MAX_RUN_COUNT,
};
use crate::run_log::{self, RunLogConfig, RunLogSession};
use crate::stats::{self, GrabReportStrategy, StatsSnapshot};

#[derive(Debug, Clone, Serialize)]
pub struct LogEventPayload {
    pub timestamp: String,
    pub owner: String,
    pub message: String,
    pub highlight: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrontendState {
    pub profiles: Vec<crate::config::Profile>,
    pub active_profile_index: usize,
    pub running_pids: Vec<String>,
    pub daily_running_pids: Vec<String>,
    pub current_version: String,
    pub default_run_time: String,
    pub stats_enabled_config: bool,
    pub skipped_version: Option<String>,
    pub update_url: Option<String>,
    pub update_source: String,
}

pub struct ExchangeTaskHandle {
    pub stop_flag: Arc<AtomicBool>,
    pub join_handle: JoinHandle<()>,
}

pub struct AppState {
    pub config: Arc<RwLock<AppConfig>>,
    pub hzgh_client: Client,
    pub stats_client: Client,
    pub exchange_tasks: Arc<Mutex<HashMap<String, ExchangeTaskHandle>>>,
    pub daily_tasks: Arc<Mutex<HashMap<String, JoinHandle<()>>>>,
    pub stopped_pids: Arc<Mutex<HashSet<String>>>,
    pub download_cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    pub stats_poller_stop: Arc<AtomicBool>,
    pub is_closing: Arc<AtomicBool>,
}

impl AppState {
    pub async fn snapshot(&self) -> FrontendState {
        let cfg = self.config.read().await;
        let ex = self.exchange_tasks.lock().await;
        let dl = self.daily_tasks.lock().await;
        FrontendState {
            profiles: cfg.profiles.clone(),
            active_profile_index: cfg.active_profile_index,
            running_pids: ex.keys().cloned().collect(),
            daily_running_pids: dl.keys().cloned().collect(),
            current_version: CURRENT_VERSION.to_string(),
            default_run_time: get_next_run_time(),
            stats_enabled_config: !cfg.stats_api_base.trim().is_empty(),
            skipped_version: cfg.skipped_version.clone(),
            update_url: cfg.update_url.clone(),
            update_source: cfg.update_source.clone(),
        }
    }

    pub async fn save(&self) -> Result<(), String> {
        let cfg = self.config.read().await;
        save_config(&cfg)
    }

    pub async fn logged_in_account_keys(&self) -> Vec<String> {
        let cfg = self.config.read().await;
        let mut keys = Vec::new();
        for p in &cfg.profiles {
            if let Some(k) = p.account_key() {
                if !keys.contains(&k) {
                    keys.push(k);
                }
            }
        }
        keys
    }
}

pub fn emit_log(app: &AppHandle, owner: &str, message: &str) {
    let ts = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let payload = LogEventPayload {
        timestamp: ts,
        owner: owner.to_string(),
        message: message.to_string(),
        highlight: message.contains("抢到"),
    };
    let _ = app.emit("log-message", payload);
}

pub async fn emit_state(app: &AppHandle, state: &AppState) {
    let snap = state.snapshot().await;
    let _ = app.emit("state-changed", snap);
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_exchange_worker(
    app: AppHandle,
    state: Arc<AppState>,
    profile_id: String,
    owner: String,
    login_name: String,
    user_id: String,
    ses_id: String,
    exchange_id: String,
    run_time: NaiveDateTime,
    wave_mode: WaveMode,
    run_count: usize,
    time_sleep_secs: f64,
    stop_flag: Arc<AtomicBool>,
) -> JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        #[cfg(mobile)]
        {
            let _ = crate::mobile::set_keep_screen_on(&app, true);
        }
        let effective_run_count = run_count.clamp(1, MAX_RUN_COUNT);
        let interval_ms = ((time_sleep_secs.max(0.0) * 1_000.0).round() as u64)
            .max(DEFAULT_MIN_INTERVAL_MS);
        let mode_detail = match wave_mode {
            WaveMode::Standard => format!("标准模式，等间隔 {}ms", interval_ms),
            WaveMode::Optimized => {
                "优化模式，前 10 枪约 100ms 间隔，-50ms 起发（50ms 硬下限），运行间隔不参与排波"
                    .to_string()
            }
        };
        emit_log(
            &app,
            &owner,
            &format!(
                "程序已启动，将在 {} 执行兑换任务，共执行 {} 次，波次模式：{}（{}）。",
                run_time.format("%Y-%m-%d %H:%M:%S"),
                effective_run_count,
                wave_mode.label(),
                mode_detail
            ),
        );
        let target_server_ms = run_time
            .and_local_timezone(Local)
            .single()
            .map(|value| value.timestamp_millis())
            .unwrap_or_else(|| run_time.and_utc().timestamp_millis());
        let engine_config = EngineConfig {
            wave_mode,
            run_count: effective_run_count,
            interval_ms,
            min_interval_ms: DEFAULT_MIN_INTERVAL_MS,
            max_in_flight: 12,
            ..EngineConfig::default()
        };

        let engine = match GrabEngine::new(
            profile_id.clone(),
            AccountCredentials {
                login_name: login_name.clone(),
                user_id: user_id.clone(),
                ses_id: ses_id.clone(),
                exchange_id: exchange_id.clone(),
            },
            engine_config,
            EngineEndpoints::production(),
        ) {
            Ok(engine) => Some(engine),
            Err(error) => {
                emit_log(&app, &owner, &format!("初始化抢券引擎失败: {error}"));
                None
            }
        };

        if let Some(engine) = engine {
            let account_key = if user_id.trim().is_empty() {
                login_name.clone()
            } else {
                user_id.clone()
            };
            let target_server_time = Local
                .timestamp_millis_opt(target_server_ms)
                .single()
                .map(|value| {
                    (
                        value.to_rfc3339_opts(SecondsFormat::Millis, false),
                        target_server_ms,
                    )
                });
            let base_client_id = {
                let cfg = state.config.read().await;
                cfg.client_id.clone()
            };
            let run_log_config = RunLogConfig {
                exchange_id: exchange_id.clone(),
                run_count: effective_run_count,
                interval_ms,
                wave_mode: wave_mode.as_str().to_string(),
            };
            let mut run_log_session = RunLogSession::start(
                run_log::new_run_id(),
                run_log_config,
                target_server_time,
                Some(base_client_id),
                &[login_name.clone(), user_id.clone(), ses_id.clone()],
            );
            let (event_sender, mut event_receiver) = mpsc::unbounded_channel();
            let app_events = app.clone();
            let owner_events = owner.clone();
            let stats_client = state.stats_client.clone();
            let cfg_arc = state.config.clone();
            let event_account_key = account_key.clone();
            let event_task = tokio::spawn(async move {
                while let Some(event) = event_receiver.recv().await {
                    match event {
                        EngineEvent::ShotFinished(diagnostic) => {
                            run_log_session.record_shot(&diagnostic);
                            let structured =
                                serde_json::to_string(&diagnostic).unwrap_or_else(|_| format!("{diagnostic:?}"));
                            emit_log(
                                &app_events,
                                &owner_events,
                                &format!("SHOT {structured}"),
                            );
                        }
                        EngineEvent::Success(success) => {
                            run_log_session.record_event(
                                "info",
                                "success",
                                &format!(
                                    "抢到票了！request_id={} shot_index={}",
                                    success.request_id, success.shot_index
                                ),
                            );
                            emit_log(
                                &app_events,
                                &owner_events,
                                &format!(
                                    "🎉 抢到票了！request_id={} 正上报统计...",
                                    success.request_id
                                ),
                            );
                            #[cfg(mobile)]
                            {
                                let _ = crate::mobile::vibrate(&app_events, 220);
                            }
                            let _ = app_events.emit(
                                "grab-success",
                                serde_json::json!({
                                    "owner": owner_events.clone(),
                                    "message": format!("中签成功 request_id={}", success.request_id),
                                    "exchange_id": success.exchange_id.clone(),
                                }),
                            );
                            let (api_base, client_id) = {
                                let cfg = cfg_arc.read().await;
                                (cfg.stats_api_base.clone(), cfg.client_id.clone())
                            };
                            let strategy = GrabReportStrategy {
                                wave_mode: success.wave_mode.as_str().to_string(),
                                run_count: success.run_count,
                                interval_ms: success.interval_ms,
                                advance_ms: success.advance_ms,
                                shot_index: success.shot_index,
                                rtt_ms: success.rtt_ms,
                            };
                            stats::spawn_report_grab_with_request_id(
                                stats_client.clone(),
                                api_base,
                                client_id,
                                success.exchange_id,
                                event_account_key.clone(),
                                success.request_id,
                                Some(strategy),
                            );
                        }
                        EngineEvent::CircuitOpened {
                            reason, message, ..
                        } => {
                            run_log_session.record_circuit_open(&reason, &message);
                            emit_log(
                                &app_events,
                                &owner_events,
                                &format!("熔断触发 {reason:?}: {message}"),
                            );
                        }
                        EngineEvent::Log(log) => {
                            run_log_session.record_engine_log(&log);
                            let message = if log.level == "info" {
                                log.message
                            } else {
                                format!("[{}] {}", log.level.to_uppercase(), log.message)
                            };
                            emit_log(&app_events, &owner_events, &message);
                        }
                    }
                }
                run_log_session
            });

            let stop_token = engine.cancellation_token();
            let run_future = engine.run(target_server_ms, Some(event_sender));
            tokio::pin!(run_future);
            let mut stop_tick = tokio::time::interval(Duration::from_millis(20));
            stop_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let run_result = loop {
                tokio::select! {
                    result = &mut run_future => break result,
                    _ = stop_tick.tick() => {
                        if stop_flag.load(Ordering::Relaxed) {
                            stop_token.cancel();
                        }
                    }
                }
            };
            let run_log_session = event_task.await.ok();
            match run_result {
                Ok(summary) => {
                    if let Some(session) = run_log_session {
                        let record = session.finish(&summary);
                        match run_log::save_run_log_record(&record) {
                            Ok(_) => {
                                let summary_view =
                                    run_log::RunLogSummaryView::from_record(&record, None);
                                let _ = app.emit("run-log-updated", summary_view);
                            }
                            Err(error) => {
                                emit_log(&app, &owner, &format!("保存运行日志失败: {error}"));
                            }
                        }
                    }
                    emit_log(
                        &app,
                        &owner,
                        &format!(
                            "引擎执行完成：排班 {}，实发 {}，取消 {}，成功 {}，熔断={:?}",
                            summary.planned_shots,
                            summary.sent_shots,
                            summary.cancelled_shots,
                            summary.success_count,
                            summary.breaker_reason
                        ),
                    );
                }
                Err(error) => emit_log(&app, &owner, &format!("抢券引擎执行失败: {error}")),
            }
        }

        // Cleanup finished task state
        let has_remaining_tasks = {
            let mut tasks = state.exchange_tasks.lock().await;
            tasks.remove(&profile_id);
            !tasks.is_empty()
        };
        #[cfg(mobile)]
        if !has_remaining_tasks {
            let _ = crate::mobile::set_keep_screen_on(&app, false);
        }
        #[cfg(desktop)]
        let _ = has_remaining_tasks;
        let was_stopped = {
            let mut stopped = state.stopped_pids.lock().await;
            stopped.remove(&profile_id)
        };
        {
            let mut cfg = state.config.write().await;
            if let Some(p) = cfg.profiles.iter_mut().find(|p| p.id == profile_id) {
                p.state.running = false;
            }
        }
        let _ = state.save().await;
        emit_state(&app, &state).await;
        if !was_stopped {
            emit_log(&app, &owner, "程序执行完成");
        }
    })
}

pub fn spawn_daily_worker(
    app: AppHandle,
    state: Arc<AppState>,
    profile_id: String,
    owner: String,
    login_name: String,
    ses_id: String,
) -> JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        emit_log(&app, &owner, "🎯 开始执行每日任务工作流");
        emit_log(&app, &owner, "========================================");
        emit_log(&app, &owner, "工作流: 登录 → 3次签到 → 评论 → 查询积分");
        emit_log(&app, &owner, "========================================");

        let mut steps: Vec<Option<Value>> = Vec::with_capacity(6);

        let parse_and_log = |res: Result<String, String>, label: &str, app: &AppHandle, owner: &str| {
            match res {
                Ok(decrypted) => {
                    emit_log(app, owner, &format_result_text(&decrypted, label));
                    serde_json::from_str::<Value>(&decrypted).ok()
                }
                Err(e) => {
                    emit_log(app, owner, &format!("{label}请求失败: {e}"));
                    None
                }
            }
        };

        emit_log(&app, &owner, "🔄 开始执行登录...");
        let r_login = daily_task_login(&state.hzgh_client, &login_name, &ses_id).await;
        steps.push(parse_and_log(r_login, "登录", &app, &owner));
        tokio::time::sleep(Duration::from_secs(1)).await;

        emit_log(&app, &owner, "🔄 开始执行3次签到...");
        for i in 1..=3 {
            emit_log(&app, &owner, &format!("第 {i} 次签到:"));
            let r_sign = daily_task_signin(&state.hzgh_client, &login_name, &ses_id).await;
            steps.push(parse_and_log(r_sign, &format!("第{i}次签到"), &app, &owner));
            tokio::time::sleep(Duration::from_secs(1)).await;
        }

        emit_log(&app, &owner, "🔄 开始执行评论...");
        let r_comment = daily_task_comment(&state.hzgh_client, &login_name, &ses_id).await;
        steps.push(parse_and_log(r_comment, "评论", &app, &owner));
        tokio::time::sleep(Duration::from_secs(1)).await;

        emit_log(&app, &owner, "🔄 开始查询积分...");
        let r_query = daily_task_query(&state.hzgh_client, &login_name, &ses_id).await;
        let query_val = parse_and_log(r_query, "查询积分", &app, &owner);
        steps.push(query_val.clone());

        let all_ok = !steps.is_empty() && steps.iter().all(|s| is_step_ok(s.as_ref()));
        if all_ok {
            emit_log(&app, &owner, "🎉 每日任务工作流执行完成!");
        } else {
            emit_log(&app, &owner, "⚠️ 每日任务有步骤未成功，请查看上方日志");
        }
        emit_log(&app, &owner, "========================================");

        let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
        {
            let mut tasks = state.daily_tasks.lock().await;
            tasks.remove(&profile_id);
        }
        {
            let mut cfg = state.config.write().await;
            if let Some(p) = cfg.profiles.iter_mut().find(|p| p.id == profile_id) {
                p.state.daily_task_done = all_ok;
                p.state.daily_task_done_date = if all_ok { today } else { String::new() };
                if let Some(ref qv) = query_val {
                    let remain = crate::config::safe_int(qv.get("remain_integral"), -1);
                    if remain >= 0 {
                        p.auth.remain_integral = remain;
                    }
                }
            }
        }
        let _ = state.save().await;
        emit_state(&app, &state).await;
        emit_log(
            &app,
            &owner,
            if all_ok {
                "每日任务执行完成"
            } else {
                "每日任务未全部成功，请查看上方日志"
            },
        );
    })
}

pub fn spawn_stats_poller(app: AppHandle, state: Arc<AppState>) {
    tauri::async_runtime::spawn(async move {
        // Give frontend a short moment to mount listeners before emitting initial stats
        tokio::time::sleep(Duration::from_millis(300)).await;
        while !state.stats_poller_stop.load(Ordering::Relaxed) {
            let (api_base, client_id) = {
                let cfg = state.config.read().await;
                (cfg.stats_api_base.clone(), cfg.client_id.clone())
            };
            if api_base.trim().is_empty() {
                let _ = app.emit("stats-updated", Option::<StatsSnapshot>::None);
            } else {
                let keys = state.logged_in_account_keys().await;
                if keys.is_empty() {
                    let _ = stats::report_online(
                        &state.stats_client,
                        &api_base,
                        &client_id,
                        "open",
                        "",
                    )
                    .await;
                } else {
                    for key in keys {
                        if state.stats_poller_stop.load(Ordering::Relaxed) {
                            return;
                        }
                        let _ = stats::report_online(
                            &state.stats_client,
                            &api_base,
                            &client_id,
                            "open",
                            &key,
                        )
                        .await;
                    }
                }
                let snap = stats::fetch_stats(&state.stats_client, &api_base).await;
                let _ = app.emit("stats-updated", snap);
            }

            for _ in 0..120 {
                if state.stats_poller_stop.load(Ordering::Relaxed) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        }
    });
}
