pub mod api;
pub mod config;
pub mod constants;
pub mod crypto;
pub mod engine;
pub mod run_log;
pub mod stats;
pub mod updater;
pub mod workers;
#[cfg(mobile)]
mod mobile;

use chrono::NaiveDateTime;
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::async_runtime::JoinHandle;
#[cfg(desktop)]
use tauri::WindowEvent;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::{Mutex, RwLock};

use crate::api::{
    build_hzgh_client, get_captcha_u067, get_qr_code, get_qr_token, get_subway_ticket_records,
    login_u004, login_u065, normalize_image_data_url, query_user_info, record_qr_visit, send_sms,
};
use crate::config::{
    get_next_run_time, load_config, mask_display_name, normalize_version, safe_int, Profile,
};
use crate::constants::{
    get_config_path, set_app_data_dir, CURRENT_VERSION, DEFAULT_UPDATE_URL, MAX_PROFILES,
};
use crate::crypto::{build_signed_payload, decrypt_data2, NO_SIGN_KEYS};
use crate::engine::{WaveMode, MAX_RUN_COUNT};
use crate::stats::{build_stats_client, report_offline};
#[cfg(desktop)]
use crate::updater::{
    cleanup_stale_update_files, download_and_verify_update, launch_windows_self_update,
};
use crate::updater::{check_for_updates, is_valid_http_url, resolve_update_url};
use crate::workers::{
    emit_log, emit_state, spawn_daily_worker, spawn_exchange_worker, spawn_stats_poller,
    AppState, ExchangeTaskHandle, FrontendState,
};

#[derive(Debug, Clone, Serialize)]
pub struct CaptchaPayload {
    pub img_data_url: String,
    pub img_uni_code: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct QrPayload {
    pub qr_data_url: String,
    pub money: String,
    pub card_no: String,
    pub deadline: String,
    pub subway_info: Value,
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgressPayload {
    pub downloaded: u64,
    pub total: u64,
    pub stage: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DownloadFinishedPayload {
    pub ok: bool,
    pub staged_path: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionExpiredPayload {
    pub profile_id: String,
    pub message: String,
}

fn json_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

#[tauri::command]
async fn get_initial_state(state: State<'_, Arc<AppState>>) -> Result<FrontendState, String> {
    Ok(state.snapshot().await)
}

#[tauri::command]
fn get_default_run_time() -> String {
    get_next_run_time()
}

#[tauri::command]
async fn select_or_create_profile(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    index: usize,
) -> Result<FrontendState, String> {
    if index >= MAX_PROFILES {
        return Err(format!("最多只能创建 {MAX_PROFILES} 个账号"));
    }
    let created_name: Option<String>;
    let switched_name: Option<String>;
    {
        let mut cfg = state.config.write().await;
        if index < cfg.profiles.len() {
            created_name = None;
            if cfg.active_profile_index != index {
                cfg.active_profile_index = index;
                switched_name = Some(cfg.profiles[index].name.clone());
            } else {
                switched_name = None;
            }
        } else {
            while cfg.profiles.len() <= index && cfg.profiles.len() < MAX_PROFILES {
                let slot = Profile::new_slot(cfg.profiles.len() + 1);
                cfg.profiles.push(slot);
            }
            cfg.active_profile_index = index.min(cfg.profiles.len().saturating_sub(1));
            created_name = Some(cfg.profiles[cfg.active_profile_index].name.clone());
            switched_name = None;
        }
    }
    state.save().await?;
    let snap = state.snapshot().await;
    if let Some(name) = created_name {
        emit_log(&app, &name, &format!("已创建 {name}，请登录"));
    } else if let Some(name) = switched_name {
        emit_log(&app, &name, &format!("已切换到 {name}"));
    }
    emit_state(&app, &state).await;
    Ok(snap)
}

#[tauri::command]
async fn delete_profile(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    index: usize,
) -> Result<FrontendState, String> {
    let pid: String;
    let name: String;
    {
        let cfg = state.config.read().await;
        if index >= cfg.profiles.len() {
            return Err("账号索引不存在".to_string());
        }
        if index == cfg.active_profile_index {
            return Err("不能删除当前选中的账号".to_string());
        }
        pid = cfg.profiles[index].id.clone();
        name = cfg.profiles[index].name.clone();
    }

    {
        let ex = state.exchange_tasks.lock().await;
        let dl = state.daily_tasks.lock().await;
        if ex.contains_key(&pid) || dl.contains_key(&pid) {
            return Err("该账号有任务正在运行，请先停止后再删除。".to_string());
        }
    }

    {
        let mut cfg = state.config.write().await;
        if index < cfg.profiles.len() {
            cfg.profiles.remove(index);
            if cfg.active_profile_index > index {
                cfg.active_profile_index -= 1;
            } else if cfg.active_profile_index >= cfg.profiles.len() {
                cfg.active_profile_index = cfg.profiles.len().saturating_sub(1);
            }
        }
    }
    state.save().await?;
    emit_log(&app, &name, &format!("已删除 {name}"));
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn update_active_config(
    state: State<'_, Arc<AppState>>,
    exchange_id: String,
    run_time: String,
    run_count: String,
    time_sleep: String,
    wave_mode: Option<String>,
) -> Result<FrontendState, String> {
    let parsed_wave_mode = match wave_mode.as_deref() {
        Some(value) if !value.trim().is_empty() => Some(WaveMode::parse(value)?),
        _ => None,
    };
    {
        let mut cfg = state.config.write().await;
        let idx = cfg.active_profile_index;
        if let Some(p) = cfg.profiles.get_mut(idx) {
            p.config.exchange_id = exchange_id;
            p.config.run_time = run_time;
            p.config.run_count = run_count;
            p.config.time_sleep = time_sleep;
            if let Some(mode) = parsed_wave_mode {
                p.config.wave_mode = mode.as_str().to_string();
            }
        }
    }
    state.save().await?;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn verify_active_session(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<FrontendState, String> {
    let (pid, owner, login_name, ses_id, valid) = {
        let cfg = state.config.read().await;
        let Some(p) = cfg.profiles.get(cfg.active_profile_index) else {
            return Ok(state.snapshot().await);
        };
        (
            p.id.clone(),
            p.owner_label(),
            p.auth.login_name.trim().to_string(),
            p.auth.ses_id.trim().to_string(),
            p.has_valid_login(),
        )
    };
    if !valid || login_name.is_empty() || ses_id.is_empty() {
        return Ok(state.snapshot().await);
    }

    let info_opt = query_user_info(&state.hzgh_client, &login_name, &ses_id).await;
    if let Some(info) = info_opt {
        let name = {
            let n = json_str(info.get("name"));
            if !n.is_empty() {
                n
            } else {
                json_str(info.get("sensitive_name"))
            }
        };
        let remain = safe_int(info.get("remain_integral"), 0);
        {
            let mut cfg = state.config.write().await;
            if let Some(p) = cfg.profiles.iter_mut().find(|p| p.id == pid) {
                if !name.is_empty() {
                    p.auth.display_name = mask_display_name(&name);
                }
                p.auth.remain_integral = remain;
            }
        }
        let _ = state.save().await;
        emit_state(&app, &state).await;
        Ok(state.snapshot().await)
    } else {
        {
            let mut cfg = state.config.write().await;
            if let Some(p) = cfg.profiles.iter_mut().find(|p| p.id == pid) {
                p.auth.is_logged_in = false;
                p.auth.user_id.clear();
                p.auth.login_name.clear();
                p.auth.ses_id.clear();
                p.auth.display_name.clear();
                p.auth.remain_integral = 0;
            }
        }
        let _ = state.save().await;
        emit_log(&app, &owner, "登录会话已失效，请重新登录");
        emit_state(&app, &state).await;
        let _ = app.emit(
            "session-expired",
            SessionExpiredPayload {
                profile_id: pid,
                message: "登录会话已失效，请重新登录。".to_string(),
            },
        );
        Ok(state.snapshot().await)
    }
}

#[tauri::command]
async fn fetch_captcha(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<CaptchaPayload, String> {
    let owner = {
        let cfg = state.config.read().await;
        cfg.profiles
            .get(cfg.active_profile_index)
            .map(Profile::owner_label)
            .unwrap_or_else(|| "未登录".to_string())
    };
    emit_log(&app, &owner, "正在获取验证码...");
    let data = get_captcha_u067(&state.hzgh_client).await.map_err(|e| {
        emit_log(&app, &owner, &format!("获取验证码失败: {e}"));
        "获取验证码失败，请稍后重试。".to_string()
    })?;
    if json_str(data.get("result")) != "0" {
        emit_log(&app, &owner, "获取验证码失败");
        return Err("获取验证码失败，请稍后重试。".to_string());
    }
    let img_uni_code = json_str(data.get("imgUniCode"));
    let img_raw = json_str(data.get("img"));
    let img_data_url = normalize_image_data_url(&img_raw, "image/jpeg")?;
    Ok(CaptchaPayload {
        img_data_url,
        img_uni_code,
    })
}

#[tauri::command]
async fn send_sms_code(
    state: State<'_, Arc<AppState>>,
    img_uni_code: String,
    phone: String,
    img_auth_code: String,
) -> Result<Value, String> {
    send_sms(&state.hzgh_client, &img_uni_code, &phone, &img_auth_code).await
}

#[tauri::command]
async fn submit_login(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    mode: String,
    img_uni_code: String,
    phone: String,
    password: String,
    img_auth_code: String,
    sms_code: String,
) -> Result<FrontendState, String> {
    let owner = {
        let cfg = state.config.read().await;
        cfg.profiles
            .get(cfg.active_profile_index)
            .map(Profile::owner_label)
            .unwrap_or_else(|| "未登录".to_string())
    };

    let login_res = if mode == "sms" {
        if phone.trim().is_empty() || sms_code.trim().is_empty() {
            return Err("手机号和短信验证码都必须填写！".to_string());
        }
        emit_log(&app, &owner, "正在提交短信验证码登录...");
        login_u065(&state.hzgh_client, &phone, &sms_code).await?
    } else {
        if phone.trim().is_empty() || password.is_empty() || img_auth_code.trim().is_empty() {
            return Err("手机号、密码和验证码都必须填写！".to_string());
        }
        emit_log(&app, &owner, "正在提交登录请求...");
        login_u004(
            &state.hzgh_client,
            &img_uni_code,
            &phone,
            &password,
            &img_auth_code,
        )
        .await?
    };

    if json_str(login_res.get("result")) != "0" {
        let msg = {
            let m = json_str(login_res.get("msg"));
            if m.is_empty() {
                "登录失败".to_string()
            } else {
                m
            }
        };
        emit_log(&app, &owner, &format!("登录失败: {msg}"));
        return Err(msg);
    }

    let login_name = {
        let ln = json_str(login_res.get("login_name"));
        if !ln.is_empty() {
            ln
        } else {
            json_str(login_res.get("user_id"))
        }
    };
    let ses_id = json_str(login_res.get("ses_id"));
    if login_name.is_empty() || ses_id.is_empty() {
        emit_log(&app, &owner, "登录响应缺少 login_name 或 ses_id");
        return Err("登录响应缺少 login_name 或 ses_id。".to_string());
    }
    let user_id = {
        let uid = json_str(login_res.get("user_id"));
        if uid.is_empty() {
            login_name.clone()
        } else {
            uid
        }
    };

    let mut display_name = String::new();
    let mut remain_integral = 0_i64;
    if let Some(user_info) = query_user_info(&state.hzgh_client, &login_name, &ses_id).await {
        display_name = {
            let n = json_str(user_info.get("name"));
            if !n.is_empty() {
                n
            } else {
                json_str(user_info.get("sensitive_name"))
            }
        };
        remain_integral = safe_int(user_info.get("remain_integral"), 0);
    }
    let display_name = mask_display_name(&display_name);

    let log_owner: String;
    let pid: String;
    {
        let mut cfg = state.config.write().await;
        let idx = cfg.active_profile_index;
        if let Some(p) = cfg.profiles.get_mut(idx) {
            p.auth.login_name = login_name.clone();
            p.auth.user_id = user_id;
            p.auth.ses_id = ses_id.clone();
            p.auth.is_logged_in = true;
            p.auth.display_name = display_name.clone();
            p.auth.remain_integral = remain_integral;
            if p.name.starts_with("账号") {
                if let Some(first_ch) = login_name.chars().next() {
                    p.name = format!("{first_ch}**");
                }
            }
            log_owner = p.owner_label();
            pid = p.id.clone();
        } else {
            log_owner = owner;
            pid = String::new();
        }
    }
    state.save().await?;

    if !display_name.is_empty() {
        emit_log(
            &app,
            &log_owner,
            &format!("欢迎, {display_name}  当前积分: {remain_integral}"),
        );
    }
    emit_log(&app, &log_owner, "登录成功，已自动填入 login_name 和 ses_id");

    if !pid.is_empty() {
        let mut started = false;
        {
            let ex = state.exchange_tasks.lock().await;
            let mut dl = state.daily_tasks.lock().await;
            if !ex.contains_key(&pid) && !dl.contains_key(&pid) {
                let handle = spawn_daily_worker(
                    app.clone(),
                    state.inner().clone(),
                    pid.clone(),
                    log_owner.clone(),
                    login_name.clone(),
                    ses_id.clone(),
                );
                dl.insert(pid, handle);
                started = true;
            }
        }
        if started {
            emit_log(&app, &log_owner, "登录成功，自动开始执行每日任务");
        }
    }
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn logout_profile(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    index: usize,
) -> Result<FrontendState, String> {
    let (pid, owner) = {
        let cfg = state.config.read().await;
        let Some(p) = cfg.profiles.get(index) else {
            return Err("账号不存在".to_string());
        };
        (p.id.clone(), p.owner_label())
    };
    {
        let ex = state.exchange_tasks.lock().await;
        let dl = state.daily_tasks.lock().await;
        if ex.contains_key(&pid) || dl.contains_key(&pid) {
            return Err("请先停止当前账号的任务后再退出登录。".to_string());
        }
    }
    {
        let mut cfg = state.config.write().await;
        cfg.active_profile_index = index;
        if let Some(p) = cfg.profiles.get_mut(index) {
            p.auth.is_logged_in = false;
            p.auth.user_id.clear();
            p.auth.login_name.clear();
            p.auth.ses_id.clear();
            p.auth.display_name.clear();
            p.auth.remain_integral = 0;
            p.state.daily_task_done = false;
            p.state.daily_task_done_date.clear();
        }
    }
    state.save().await?;
    emit_log(&app, &owner, "已退出登录");
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn start_exchange(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    exchange_id: String,
    run_time: String,
    run_count: String,
    time_sleep: String,
    wave_mode: String,
) -> Result<FrontendState, String> {
    let wave_mode = WaveMode::parse(&wave_mode)?;
    let (pid, owner, login_name, user_id, ses_id) = {
        let mut cfg = state.config.write().await;
        let idx = cfg.active_profile_index;
        let Some(p) = cfg.profiles.get_mut(idx) else {
            return Err("未选中账号".to_string());
        };
        if !p.has_valid_login() {
            return Err("请先登录账号！".to_string());
        }
        p.config.exchange_id = exchange_id.clone();
        p.config.run_time = run_time.clone();
        p.config.run_count = run_count.clone();
        p.config.time_sleep = time_sleep.clone();
        p.config.wave_mode = wave_mode.as_str().to_string();

        let ln = p.auth.login_name.trim().to_string();
        let uid = if p.auth.user_id.trim().is_empty() {
            ln.clone()
        } else {
            p.auth.user_id.trim().to_string()
        };
        (
            p.id.clone(),
            p.owner_label(),
            ln,
            uid,
            p.auth.ses_id.trim().to_string(),
        )
    };

    if login_name.is_empty()
        || ses_id.is_empty()
        || exchange_id.trim().is_empty()
        || run_time.trim().is_empty()
        || run_count.trim().is_empty()
        || (wave_mode == WaveMode::Standard && time_sleep.trim().is_empty())
    {
        return Err("所有字段都必须填写！".to_string());
    }

    let count_val = run_count
        .trim()
        .parse::<usize>()
        .map_err(|_| "RUN_COUNT 和 timeSleep 必须是数字，RUN_TIME 格式必须正确！".to_string())?;
    if count_val == 0 || count_val > MAX_RUN_COUNT {
        return Err(format!("运行次数必须是 1~{} 之间的正整数", MAX_RUN_COUNT));
    }
    let sleep_text = time_sleep.trim();
    let sleep_val = if sleep_text.is_empty() {
        if wave_mode == WaveMode::Standard {
            return Err("所有字段都必须填写！".to_string());
        }
        0.1
    } else {
        match sleep_text.parse::<f64>() {
            Ok(value) if value.is_finite() => {
                if wave_mode == WaveMode::Optimized {
                    // 优化模式下运行间隔不参与排波，历史脏值按 50ms 硬下限归一化，不阻断启动
                    value.max(0.05)
                } else if value < 0.05 {
                    return Err("运行间隔不能小于 0.05 秒".to_string());
                } else {
                    value
                }
            }
            _ if wave_mode == WaveMode::Optimized => 0.1,
            _ => {
                return Err(
                    "RUN_COUNT 和 timeSleep 必须是数字，RUN_TIME 格式必须正确！".to_string(),
                )
            }
        }
    };
    let parsed_time = NaiveDateTime::parse_from_str(run_time.trim(), "%Y-%m-%d %H:%M:%S")
        .map_err(|_| "RUN_COUNT 和 timeSleep 必须是数字，RUN_TIME 格式必须正确！".to_string())?;

    {
        let ex = state.exchange_tasks.lock().await;
        let dl = state.daily_tasks.lock().await;
        if ex.contains_key(&pid) || dl.contains_key(&pid) {
            return Err("该账号任务已在运行中。".to_string());
        }
    }

    {
        let mut cfg = state.config.write().await;
        if let Some(p) = cfg.profiles.iter_mut().find(|p| p.id == pid) {
            p.state.running = true;
        }
    }
    state.save().await?;

    let stop_flag = Arc::new(AtomicBool::new(false));
    let join_handle = spawn_exchange_worker(
        app.clone(),
        state.inner().clone(),
        pid.clone(),
        owner.clone(),
        login_name,
        user_id,
        ses_id,
        exchange_id,
        parsed_time,
        wave_mode,
        count_val,
        sleep_val,
        stop_flag.clone(),
    );
    {
        let mut ex = state.exchange_tasks.lock().await;
        ex.insert(
            pid,
            ExchangeTaskHandle {
                stop_flag,
                join_handle,
            },
        );
    }
    emit_log(&app, &owner, "程序启动中...");
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn stop_exchange(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<FrontendState, String> {
    let (pid, owner) = {
        let mut cfg = state.config.write().await;
        let idx = cfg.active_profile_index;
        let Some(p) = cfg.profiles.get_mut(idx) else {
            return Ok(state.snapshot().await);
        };
        p.state.running = false;
        (p.id.clone(), p.owner_label())
    };
    {
        let ex = state.exchange_tasks.lock().await;
        if let Some(handle) = ex.get(&pid) {
            let mut stopped = state.stopped_pids.lock().await;
            stopped.insert(pid.clone());
            handle.stop_flag.store(true, Ordering::Relaxed);
        }
    }
    let _ = state.save().await;
    emit_log(&app, &owner, "程序已停止");
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn get_recent_run_logs(
    limit: Option<usize>,
) -> Result<Vec<run_log::RunLogSummaryView>, String> {
    let limit = limit
        .unwrap_or(run_log::MAX_RUN_LOGS)
        .clamp(1, run_log::MAX_RUN_LOGS);
    Ok(run_log::list_recent_summaries(limit))
}

#[tauri::command]
async fn upload_run_log(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    run_id: String,
) -> Result<run_log::RunLogUploadResult, String> {
    let (api_base, base_client_id) = {
        let cfg = state.config.read().await;
        (cfg.stats_api_base.clone(), cfg.client_id.clone())
    };
    let result = run_log::upload_saved_run_log(
        &state.stats_client,
        &api_base,
        &base_client_id,
        &run_id,
    )
    .await
    .map_err(|error| error.to_string())?;
    if let Some(summary) = run_log::list_recent_summaries(run_log::MAX_RUN_LOGS)
        .into_iter()
        .find(|summary| summary.run_id == result.run_id)
    {
        let _ = app.emit("run-log-updated", summary);
    }
    Ok(result)
}

#[tauri::command]
async fn run_daily_task(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<FrontendState, String> {
    let (pid, owner, login_name, ses_id) = {
        let cfg = state.config.read().await;
        let Some(p) = cfg.profiles.get(cfg.active_profile_index) else {
            return Err("未选中账号".to_string());
        };
        if !p.has_valid_login() {
            return Err("LOGIN_NAME和SES_ID字段必须填写！".to_string());
        }
        (
            p.id.clone(),
            p.owner_label(),
            p.auth.login_name.trim().to_string(),
            p.auth.ses_id.trim().to_string(),
        )
    };
    {
        let ex = state.exchange_tasks.lock().await;
        let dl = state.daily_tasks.lock().await;
        if ex.contains_key(&pid) || dl.contains_key(&pid) {
            return Err("该账号每日任务正在执行中。".to_string());
        }
    }

    let handle = spawn_daily_worker(app.clone(), state.inner().clone(), pid.clone(), owner, login_name, ses_id);
    {
        let mut dl = state.daily_tasks.lock().await;
        dl.insert(pid, handle);
    }
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn load_qr_code(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<QrPayload, String> {
    let (owner, login_name, ses_id) = {
        let cfg = state.config.read().await;
        let Some(p) = cfg.profiles.get(cfg.active_profile_index) else {
            return Err("未选中账号".to_string());
        };
        (
            p.owner_label(),
            p.auth.login_name.trim().to_string(),
            p.auth.ses_id.trim().to_string(),
        )
    };

    if login_name.is_empty() || ses_id.is_empty() {
        return Err("请先登录获取 login_name 和 ses_id".to_string());
    }

    emit_log(&app, &owner, "正在获取绿色出行码 token...");
    let token = get_qr_token(&state.hzgh_client, &login_name, &ses_id)
        .await?
        .filter(|t| !t.is_empty())
        .ok_or_else(|| {
            emit_log(&app, &owner, "获取 token 失败");
            "获取 token 失败，请检查登录状态".to_string()
        })?;
    let preview: String = token.chars().take(20).collect();
    emit_log(&app, &owner, &format!("token 获取成功: {preview}..."));

    emit_log(&app, &owner, "正在获取乘车码数据...");
    let result = get_qr_code(&state.hzgh_client, &token).await?;
    if json_str(result.get("respCode")) != "00" {
        emit_log(&app, &owner, "获取乘车码数据失败");
        return Err("获取乘车码数据失败".to_string());
    }

    let data = result.get("data").cloned().unwrap_or(Value::Null);
    let qr_raw = json_str(data.get("qrcodeImage"));
    let qr_data_url = normalize_image_data_url(&qr_raw, "image/png")
        .map_err(|_| "服务端未返回图片，请确认接口参数".to_string())?;
    let money = {
        let m = json_str(data.get("money"));
        if m.is_empty() {
            "0".to_string()
        } else {
            m
        }
    };
    let card_no = json_str(data.get("trafficCardNo"));
    let deadline = json_str(data.get("deadTime"));

    emit_log(&app, &owner, "正在查询地铁优惠券统计...");
    let subway_info = match get_subway_ticket_records(&state.hzgh_client, &login_name, &ses_id, "1").await {
        Ok(res) if json_str(res.get("result")) == "0" => res,
        Ok(_) => {
            emit_log(&app, &owner, "地铁优惠券统计查询失败，已跳过展示");
            serde_json::json!({"list": []})
        }
        Err(e) => {
            emit_log(&app, &owner, &format!("地铁优惠券统计查询失败: {e}"));
            serde_json::json!({"list": []})
        }
    };

    emit_log(&app, &owner, "绿色出行码展示完成");
    let client_bg = state.hzgh_client.clone();
    tokio::spawn(async move {
        let _ = record_qr_visit(&client_bg, &login_name).await;
    });

    Ok(QrPayload {
        qr_data_url,
        money,
        card_no,
        deadline,
        subway_info,
    })
}

#[tauri::command]
async fn load_subway_tickets(
    state: State<'_, Arc<AppState>>,
    award_type: String,
) -> Result<Value, String> {
    let (login_name, ses_id) = {
        let cfg = state.config.read().await;
        let Some(p) = cfg.profiles.get(cfg.active_profile_index) else {
            return Ok(serde_json::json!({"list": []}));
        };
        (
            p.auth.login_name.trim().to_string(),
            p.auth.ses_id.trim().to_string(),
        )
    };
    if login_name.is_empty() || ses_id.is_empty() {
        return Ok(serde_json::json!({"list": []}));
    }
    match get_subway_ticket_records(&state.hzgh_client, &login_name, &ses_id, &award_type).await {
        Ok(res) if json_str(res.get("result")) == "0" => Ok(res),
        _ => Ok(serde_json::json!({"list": []})),
    }
}

#[tauri::command]
async fn check_update(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    manual: bool,
) -> Result<(), String> {
    let (owner, update_source, update_url, skipped_version) = {
        let cfg = state.config.read().await;
        let owner = cfg
            .profiles
            .get(cfg.active_profile_index)
            .map(Profile::owner_label)
            .unwrap_or_else(|| "系统".to_string());
        let valid_url = cfg
            .update_url
            .as_deref()
            .filter(|u| is_valid_http_url(u))
            .map(|u| u.to_string());
        (
            owner,
            cfg.update_source.clone(),
            valid_url,
            cfg.skipped_version.clone(),
        )
    };
    let resolved_url = resolve_update_url(&update_source, update_url.as_deref());
    emit_log(&app, &owner, "正在检查更新...");
    let res = check_for_updates(Some(&resolved_url), Some(CURRENT_VERSION), manual).await;
    if !res.ok {
        emit_log(&app, &owner, &res.message);
    } else if !res.has_update {
        emit_log(
            &app,
            &owner,
            &format!("当前已是最新版本 (v{CURRENT_VERSION})"),
        );
    } else if !res.manual
        && !res.force
        && skipped_version.as_deref() == Some(res.latest_version.as_str())
    {
        emit_log(
            &app,
            &owner,
            &format!(
                "发现新版本 v{}（已跳过提醒，可点击右上角手动更新）",
                res.latest_version
            ),
        );
    } else {
        emit_log(&app, &owner, &format!("发现新版本 v{}", res.latest_version));
    }
    let _ = app.emit("update-checked", res);
    Ok(())
}

#[tauri::command]
async fn set_update_source(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    source: String,
) -> Result<FrontendState, String> {
    let normalized = match source.trim().to_ascii_lowercase().as_str() {
        "server" => "server",
        "github" => "github",
        _ => return Err("无效的更新源".to_string()),
    };
    let owner: String;
    {
        let mut cfg = state.config.write().await;
        cfg.update_source = normalized.to_string();
        cfg.update_url = None;
        owner = cfg
            .profiles
            .get(cfg.active_profile_index)
            .map(Profile::owner_label)
            .unwrap_or_else(|| "系统".to_string());
    }
    state.save().await?;
    emit_log(
        &app,
        &owner,
        &format!(
            "更新源已切换为 {}",
            if normalized == "server" { "服务器" } else { "GitHub" }
        ),
    );
    emit_state(&app, &state).await;
    Ok(state.snapshot().await)
}

#[tauri::command]
async fn skip_version(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    version: String,
) -> Result<(), String> {
    let norm = normalize_version(&version);
    let owner: String;
    {
        let mut cfg = state.config.write().await;
        cfg.skipped_version = if norm.is_empty() { None } else { Some(norm.clone()) };
        owner = cfg
            .profiles
            .get(cfg.active_profile_index)
            .map(Profile::owner_label)
            .unwrap_or_else(|| "系统".to_string());
    }
    state.save().await?;
    emit_log(&app, &owner, &format!("已跳过版本 v{norm}"));
    emit_state(&app, &state).await;
    Ok(())
}

#[tauri::command]
async fn start_update_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    download_url: String,
    sha256: String,
    size: u64,
) -> Result<(), String> {
    #[cfg(desktop)]
    {
        let cancel_flag = Arc::new(AtomicBool::new(false));
        {
            let mut slot = state.download_cancel.lock().await;
            if let Some(prev) = slot.replace(cancel_flag.clone()) {
                prev.store(true, Ordering::Relaxed);
            }
        }

        let app_dl = app.clone();
        tokio::spawn(async move {
            let app_prog = app_dl.clone();
            let res = download_and_verify_update(
                &download_url,
                &sha256,
                None,
                size,
                cancel_flag,
                move |downloaded, total, stage| {
                    let _ = app_prog.emit(
                        "update-download-progress",
                        DownloadProgressPayload {
                            downloaded,
                            total,
                            stage: stage.to_string(),
                        },
                    );
                },
            )
            .await;

            match res {
                Ok(staged_path) => {
                    let _ = app_dl.emit(
                        "update-download-finished",
                        DownloadFinishedPayload {
                            ok: true,
                            staged_path: staged_path.to_string_lossy().to_string(),
                            message: "下载并校验完成".to_string(),
                        },
                    );
                }
                Err(err) => {
                    let _ = app_dl.emit(
                        "update-download-finished",
                        DownloadFinishedPayload {
                            ok: false,
                            staged_path: String::new(),
                            message: err,
                        },
                    );
                }
            }
        });
        Ok(())
    }
    #[cfg(mobile)]
    {
        let _ = (app, state, download_url, sha256, size);
        Err("移动端不支持应用内下载，请通过系统浏览器下载并安装 APK".to_string())
    }
}

#[tauri::command]
async fn cancel_update_download(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let slot = state.download_cancel.lock().await;
    if let Some(flag) = slot.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
async fn apply_update_and_restart(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    staged_path: String,
    latest_version: String,
) -> Result<(), String> {
    #[cfg(desktop)]
    {
        let owner = {
            let cfg = state.config.read().await;
            cfg.profiles
                .get(cfg.active_profile_index)
                .map(Profile::owner_label)
                .unwrap_or_else(|| "系统".to_string())
        };
        stop_all_tasks_gracefully(&state).await;
        let _ = state.save().await;

        launch_windows_self_update(&PathBuf::from(&staged_path), None, None, true)?;
        emit_log(
            &app,
            &owner,
            &format!("校验通过，正在替换为 v{latest_version} 并重启..."),
        );

        let app_exit = app.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(120)).await;
            app_exit.exit(0);
        });
        Ok(())
    }
    #[cfg(mobile)]
    {
        let _ = (app, state, staged_path, latest_version);
        Err("移动端不支持原地替换，请通过系统浏览器下载新版 APK".to_string())
    }
}

#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    if !is_valid_http_url(&url) {
        return Err("无效的链接地址".to_string());
    }
    #[cfg(all(desktop, windows))]
    {
        let _ = &app;
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url.trim()])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| format!("无法打开浏览器: {e}"))?;
        Ok(())
    }
    #[cfg(all(desktop, not(windows)))]
    {
        let _ = (&app, url);
        Err("当前平台暂不支持自动打开浏览器".to_string())
    }
    #[cfg(mobile)]
    {
        crate::mobile::open_url(&app, url.trim())
    }
}

#[tauri::command]
fn set_keep_screen_on(app: AppHandle, enabled: bool) -> Result<(), String> {
    #[cfg(mobile)]
    {
        crate::mobile::set_keep_screen_on(&app, enabled)
    }
    #[cfg(desktop)]
    {
        let _ = (app, enabled);
        Ok(())
    }
}

#[tauri::command]
fn vibrate(app: AppHandle, duration_ms: Option<u64>) -> Result<(), String> {
    let duration = duration_ms.unwrap_or(180);
    #[cfg(mobile)]
    {
        crate::mobile::vibrate(&app, duration)
    }
    #[cfg(desktop)]
    {
        let _ = (app, duration);
        Ok(())
    }
}

async fn stop_all_tasks_gracefully(state: &Arc<AppState>) {
    state.stats_poller_stop.store(true, Ordering::Relaxed);
    {
        let dl = state.download_cancel.lock().await;
        if let Some(flag) = dl.as_ref() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    let handles: Vec<JoinHandle<()>> = {
        let mut ex = state.exchange_tasks.lock().await;
        ex.drain()
            .map(|(_, h)| {
                h.stop_flag.store(true, Ordering::Relaxed);
                h.join_handle
            })
            .collect()
    };
    for h in handles {
        let _ = tokio::time::timeout(Duration::from_secs(3), h).await;
    }

    let daily_handles: Vec<JoinHandle<()>> = {
        let mut dl = state.daily_tasks.lock().await;
        dl.drain().map(|(_, h)| h).collect()
    };
    for h in daily_handles {
        let _ = tokio::time::timeout(Duration::from_secs(5), h).await;
    }

    let (api_base, client_id) = {
        let cfg = state.config.read().await;
        (cfg.stats_api_base.clone(), cfg.client_id.clone())
    };
    if !api_base.trim().is_empty() {
        let keys = state.logged_in_account_keys().await;
        if keys.is_empty() {
            let _ = report_offline(&state.stats_client, &api_base, &client_id, "").await;
        } else {
            for k in keys {
                let _ = report_offline(&state.stats_client, &api_base, &client_id, &k).await;
            }
        }
    }
}

fn run_smoke_test(args: &[String]) -> Result<(), String> {
    let mut smoke_log: Option<PathBuf> = None;
    let mut expect_version: Option<String> = None;

    for arg in args {
        if let Some(v) = arg.strip_prefix("--smoke-log=") {
            smoke_log = Some(PathBuf::from(v));
        } else if let Some(v) = arg.strip_prefix("--expect-version=") {
            expect_version = Some(v.to_string());
        }
    }

    let check = (|| -> Result<(), String> {
        if !is_valid_http_url(DEFAULT_UPDATE_URL) {
            return Err(format!("Invalid DEFAULT_UPDATE_URL: {DEFAULT_UPDATE_URL}"));
        }
        if let Some(exp) = expect_version {
            let norm = normalize_version(&exp);
            if CURRENT_VERSION != norm {
                return Err(format!(
                    "Version mismatch: {CURRENT_VERSION} vs {norm}"
                ));
            }
        }
        if get_config_path().as_os_str().is_empty() {
            return Err("Empty config path".to_string());
        }
        let payload = build_signed_payload(
            vec![
                ("channel", Value::String("02".to_string())),
                ("login_name", Value::String("13800138000".to_string())),
            ],
            &["login_name"],
            NO_SIGN_KEYS,
        )?;
        if payload.get("sign").is_none() || payload.get("dec_key").is_none() {
            return Err("Crypto smoke check failed".to_string());
        }
        if decrypt_data2("short").is_ok() {
            return Err("Unexpected decrypt success on invalid input".to_string());
        }
        Ok(())
    })();

    match check {
        Ok(()) => {
            if let Some(path) = smoke_log {
                if let Some(parent) = path.parent() {
                    if !parent.as_os_str().is_empty() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                }
                std::fs::write(&path, "OK\n").map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        Err(err) => {
            if let Some(path) = smoke_log {
                let _ = std::fs::write(&path, format!("FAIL: {err}\n"));
            }
            Err(err)
        }
    }
}

fn handle_smoke_test_args() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--smoke-test") {
        return false;
    }
    if let Err(err) = run_smoke_test(&args) {
        eprintln!("{err}");
        std::process::exit(1);
    }
    true
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if handle_smoke_test_args() {
        return;
    }

    let builder = tauri::Builder::default();
    #[cfg(mobile)]
    let builder = builder.plugin(crate::mobile::init());
    let builder = builder
        .setup(move |app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| std::io::Error::other(format!("无法解析应用数据目录: {e}")))?;
            std::fs::create_dir_all(&data_dir)?;
            set_app_data_dir(data_dir);

            #[cfg(desktop)]
            cleanup_stale_update_files();

            let (loaded_cfg, config_warning) = load_config();
            let hzgh_client =
                build_hzgh_client().map_err(std::io::Error::other)?;
            let stats_client = build_stats_client();
            let state = Arc::new(AppState {
                config: Arc::new(RwLock::new(loaded_cfg)),
                hzgh_client,
                stats_client,
                exchange_tasks: Arc::new(Mutex::new(HashMap::new())),
                daily_tasks: Arc::new(Mutex::new(HashMap::new())),
                stopped_pids: Arc::new(Mutex::new(HashSet::new())),
                download_cancel: Arc::new(Mutex::new(None)),
                stats_poller_stop: Arc::new(AtomicBool::new(false)),
                is_closing: Arc::new(AtomicBool::new(false)),
            });
            app.manage(state.clone());

            #[cfg(desktop)]
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_title(&format!("AutoTicket {CURRENT_VERSION} - 免费开源使用"));
            }

            let handle = app.handle().clone();
            spawn_stats_poller(handle.clone(), state);

            if let Some(warn) = config_warning {
                let h2 = handle.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                    emit_log(&h2, "系统", &warn);
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_initial_state,
            get_default_run_time,
            select_or_create_profile,
            delete_profile,
            update_active_config,
            verify_active_session,
            fetch_captcha,
            send_sms_code,
            submit_login,
            logout_profile,
            start_exchange,
            stop_exchange,
            get_recent_run_logs,
            upload_run_log,
            run_daily_task,
            load_qr_code,
            load_subway_tickets,
            check_update,
            set_update_source,
            skip_version,
            start_update_download,
            cancel_update_download,
            apply_update_and_restart,
            open_external_url,
            set_keep_screen_on,
            vibrate,
        ]);

    #[cfg(desktop)]
    let builder = builder.on_window_event(|window, event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            let app = window.app_handle().clone();
            let state = app.state::<Arc<AppState>>().inner().clone();
            if state
                .is_closing
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                api.prevent_close();
                tauri::async_runtime::spawn(async move {
                    let _ = state.save().await;
                    stop_all_tasks_gracefully(&state).await;
                    app.exit(0);
                });
            }
        }
    });

    builder
        .run(tauri::generate_context!())
        .expect("error while running AutoTicket-rs");
}
