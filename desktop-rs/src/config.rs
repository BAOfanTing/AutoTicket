use chrono::{Duration, Local, NaiveDate, NaiveDateTime, NaiveTime};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fs;
use std::path::Path;
use uuid::Uuid;

use crate::constants::{get_config_path, DEFAULT_STATS_API_BASE, MAX_PROFILES};

/// 将显示名称脱敏为“姓 + **”，仅保留首个 Unicode 字符。
pub fn mask_display_name(name: &str) -> String {
    match name.trim().chars().next() {
        Some(first) => format!("{first}**"),
        None => String::new(),
    }
}

/// Safely parses integer-like JSON values (int, float, numeric string, null) matching Python `safe_int`.
pub fn safe_int(val: Option<&Value>, default: i64) -> i64 {
    let Some(v) = val else {
        return default;
    };
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(f) = n.as_f64() {
                f as i64
            } else {
                default
            }
        }
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return default;
            }
            if let Ok(i) = trimmed.parse::<i64>() {
                i
            } else if let Ok(f) = trimmed.parse::<f64>() {
                f as i64
            } else {
                default
            }
        }
        _ => default,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProfileAuth {
    #[serde(default)]
    pub login_name: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub ses_id: String,
    #[serde(default)]
    pub is_logged_in: bool,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub remain_integral: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileConfig {
    #[serde(default = "default_exchange_id")]
    pub exchange_id: String,
    #[serde(default = "get_next_run_time")]
    pub run_time: String,
    #[serde(default = "default_run_count")]
    pub run_count: String,
    #[serde(default = "default_time_sleep")]
    pub time_sleep: String,
    #[serde(default = "default_wave_mode")]
    pub wave_mode: String,
}

fn default_exchange_id() -> String {
    "10".to_string()
}

fn default_run_count() -> String {
    "10".to_string()
}

fn default_time_sleep() -> String {
    "0.1".to_string()
}

fn default_wave_mode() -> String {
    "optimized".to_string()
}

impl Default for ProfileConfig {
    fn default() -> Self {
        Self {
            exchange_id: default_exchange_id(),
            run_time: get_next_run_time(),
            run_count: default_run_count(),
            time_sleep: default_time_sleep(),
            wave_mode: default_wave_mode(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProfileState {
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub daily_task_done: bool,
    #[serde(default)]
    pub daily_task_done_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub auth: ProfileAuth,
    #[serde(default)]
    pub config: ProfileConfig,
    #[serde(default)]
    pub state: ProfileState,
}

impl Profile {
    pub fn new_slot(slot_num: usize) -> Self {
        let ts = chrono::Utc::now().timestamp();
        Self {
            id: format!("profile_{slot_num}_{ts}"),
            name: format!("账号{slot_num}"),
            auth: ProfileAuth::default(),
            config: ProfileConfig::default(),
            state: ProfileState::default(),
        }
    }

    pub fn has_valid_login(&self) -> bool {
        self.auth.is_logged_in
            && !self.auth.login_name.trim().is_empty()
            && !self.auth.ses_id.trim().is_empty()
    }

    pub fn account_key(&self) -> Option<String> {
        if !self.has_valid_login() {
            return None;
        }
        let k = if !self.auth.user_id.trim().is_empty() {
            self.auth.user_id.trim()
        } else {
            self.auth.login_name.trim()
        };
        if k.is_empty() {
            None
        } else {
            Some(k.to_string())
        }
    }

    pub fn owner_label(&self) -> String {
        if !self.auth.display_name.trim().is_empty() {
            mask_display_name(&self.auth.display_name)
        } else if !self.auth.login_name.trim().is_empty() {
            mask_display_name(&self.auth.login_name)
        } else {
            let fallback = self.name.trim();
            if fallback.starts_with("账号") {
                fallback.to_string()
            } else {
                mask_display_name(fallback)
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub profiles: Vec<Profile>,
    #[serde(default)]
    pub active_profile_index: usize,
    #[serde(default)]
    pub client_id: String,
    #[serde(default = "default_stats_api_base")]
    pub stats_api_base: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_url: Option<String>,
    #[serde(default = "default_update_source")]
    pub update_source: String,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

fn default_stats_api_base() -> String {
    DEFAULT_STATS_API_BASE.to_string()
}

fn default_update_source() -> String {
    "server".to_string()
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            profiles: vec![Profile::new_slot(1)],
            active_profile_index: 0,
            client_id: Uuid::new_v4().simple().to_string(),
            stats_api_base: DEFAULT_STATS_API_BASE.to_string(),
            skipped_version: None,
            update_url: None,
            update_source: default_update_source(),
            extra: Map::new(),
        }
    }
}

/// Computes the next run time matching Python `get_next_run_time()`:
/// < 07:00 -> today 07:00; 07:00..11:30 -> today 11:30; 11:30..17:00 -> today 17:00; >= 17:00 -> tomorrow 07:00.
pub fn get_next_run_time() -> String {
    let now = Local::now().naive_local();
    next_run_time_from(now)
}

pub fn next_run_time_from(now: NaiveDateTime) -> String {
    let today: NaiveDate = now.date();
    let t07 = NaiveDateTime::new(today, NaiveTime::from_hms_opt(7, 0, 0).unwrap());
    let t1130 = NaiveDateTime::new(today, NaiveTime::from_hms_opt(11, 30, 0).unwrap());
    let t17 = NaiveDateTime::new(today, NaiveTime::from_hms_opt(17, 0, 0).unwrap());
    let t07_next = NaiveDateTime::new(
        today + Duration::days(1),
        NaiveTime::from_hms_opt(7, 0, 0).unwrap(),
    );

    let chosen = if now < t07 {
        t07
    } else if now < t1130 {
        t1130
    } else if now < t17 {
        t17
    } else {
        t07_next
    };

    chosen.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn normalize_version(version_str: &str) -> String {
    let raw = version_str.trim();
    if let Some(stripped) = raw.strip_prefix('v').or_else(|| raw.strip_prefix('V')) {
        stripped.trim().to_string()
    } else {
        raw.to_string()
    }
}

/// Ensures `active_profile_index` selects a logged-in profile if the current one isn't logged in.
pub fn apply_active_profile(cfg: &mut AppConfig) {
    if cfg.profiles.is_empty() {
        cfg.active_profile_index = 0;
        return;
    }
    if cfg.active_profile_index >= cfg.profiles.len() {
        cfg.active_profile_index = 0;
    }
    if cfg.profiles[cfg.active_profile_index].has_valid_login() {
        return;
    }
    for (idx, p) in cfg.profiles.iter().enumerate() {
        if p.has_valid_login() {
            cfg.active_profile_index = idx;
            return;
        }
    }
}

/// Loads `config.json` from `path` (or default config path), migrating legacy schemas and backing up corrupt files.
pub fn load_config_from(path: &Path) -> (AppConfig, Option<String>) {
    let mut warning: Option<String> = None;

    let mut cfg = if path.exists() {
        match fs::read_to_string(path).and_then(|txt| {
            serde_json::from_str::<Value>(&txt)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
        }) {
            Ok(Value::Object(mut obj)) => {
                // Legacy single-account migration
                let has_profiles = obj
                    .get("profiles")
                    .and_then(Value::as_array)
                    .map(|a| !a.is_empty())
                    .unwrap_or(false);
                let legacy_login = obj
                    .get("login_name")
                    .and_then(Value::as_str)
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);

                if !has_profiles && legacy_login {
                    let today = Local::now().date_naive().format("%Y-%m-%d").to_string();
                    let done_date = obj
                        .get("daily_task_done_date")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let migrated = Profile {
                        id: "profile_1".to_string(),
                        name: "账号1".to_string(),
                        auth: ProfileAuth {
                            login_name: obj
                                .get("login_name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            user_id: obj
                                .get("user_id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            ses_id: obj
                                .get("ses_id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            is_logged_in: obj
                                .get("is_logged_in")
                                .and_then(Value::as_bool)
                                .unwrap_or(false),
                            display_name: obj
                                .get("user_name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string(),
                            remain_integral: safe_int(obj.get("remain_integral"), 0),
                        },
                        config: ProfileConfig {
                            exchange_id: obj
                                .get("exchange_id")
                                .and_then(Value::as_str)
                                .unwrap_or("10")
                                .to_string(),
                            run_time: get_next_run_time(),
                            run_count: obj
                                .get("run_count")
                                .and_then(Value::as_str)
                                .unwrap_or("10")
                                .to_string(),
                            time_sleep: obj
                                .get("time_sleep")
                                .and_then(Value::as_str)
                                .unwrap_or("0.1")
                                .to_string(),
                            wave_mode: default_wave_mode(),
                        },
                        state: ProfileState {
                            running: false,
                            daily_task_done: !done_date.is_empty() && done_date == today,
                            daily_task_done_date: done_date,
                        },
                    };
                    obj.insert(
                        "profiles".to_string(),
                        Value::Array(vec![serde_json::to_value(migrated).unwrap()]),
                    );
                    obj.insert("active_profile_index".to_string(), Value::Number(0.into()));
                }

                // Coerce stringified remain_integral or active_profile_index safely before deserializing
                if let Some(Value::Array(arr)) = obj.get_mut("profiles") {
                    for p in arr.iter_mut() {
                        if let Some(auth) = p.get_mut("auth").and_then(Value::as_object_mut) {
                            let coerced = safe_int(auth.get("remain_integral"), 0);
                            auth.insert("remain_integral".to_string(), Value::Number(coerced.into()));
                            if let Some(name) = auth.get("display_name").and_then(Value::as_str) {
                                let masked = mask_display_name(name);
                                if masked != name {
                                    auth.insert("display_name".to_string(), Value::String(masked));
                                }
                            }
                        }
                        if let Some(cfg_obj) = p.get_mut("config").and_then(Value::as_object_mut) {
                            if let Some(rt) = cfg_obj.get("run_time").and_then(Value::as_str) {
                                if rt.trim().is_empty() {
                                    cfg_obj.insert("run_time".to_string(), Value::String(get_next_run_time()));
                                }
                            }
                        }
                    }
                }
                let active_idx = safe_int(obj.get("active_profile_index"), 0).max(0) as usize;
                obj.insert(
                    "active_profile_index".to_string(),
                    Value::Number((active_idx as u64).into()),
                );

                match serde_json::from_value::<AppConfig>(Value::Object(obj)) {
                    Ok(mut parsed) => {
                        if let Some(ref sv) = parsed.skipped_version {
                            let norm = normalize_version(sv);
                            parsed.skipped_version = if norm.is_empty() { None } else { Some(norm) };
                        }
                        if let Some(ref uu) = parsed.update_url {
                            let trimmed = uu.trim().to_string();
                            parsed.update_url = if trimmed.is_empty() { None } else { Some(trimmed) };
                        }
                        let legacy_server = parsed
                            .update_url
                            .as_deref()
                            .map(|u| u.to_ascii_lowercase().contains("relx5th.space"))
                            .unwrap_or(false);
                        let normalized_source = parsed.update_source.trim().to_ascii_lowercase();
                        parsed.update_source = if legacy_server {
                            "server".to_string()
                        } else if parsed.update_url.is_some() {
                            "github".to_string()
                        } else if normalized_source == "github" {
                            "github".to_string()
                        } else {
                            "server".to_string()
                        };
                        parsed
                    }
                    Err(e) => {
                        backup_corrupt(path);
                        warning = Some(format!("配置文件读取失败，已重置为默认配置：{e}"));
                        AppConfig::default()
                    }
                }
            }
            Ok(_) => {
                backup_corrupt(path);
                warning = Some("配置文件格式不正确（顶层不是对象），已重置为默认配置".to_string());
                AppConfig::default()
            }
            Err(e) => {
                backup_corrupt(path);
                warning = Some(format!("配置文件读取失败，已重置为默认配置：{e}"));
                AppConfig::default()
            }
        }
    } else {
        AppConfig::default()
    };

    if cfg.client_id.trim().is_empty() {
        cfg.client_id = Uuid::new_v4().simple().to_string();
    }
    if cfg.profiles.is_empty() {
        cfg.profiles.push(Profile::new_slot(1));
    }
    if cfg.profiles.len() > MAX_PROFILES {
        let total = cfg.profiles.len();
        let dropped = total - MAX_PROFILES;
        cfg.profiles.truncate(MAX_PROFILES);
        if cfg.active_profile_index >= cfg.profiles.len() {
            cfg.active_profile_index = 0;
        }
        let msg = format!(
            "配置文件包含 {total} 个账号，超过上限 {MAX_PROFILES}，已保留前 {MAX_PROFILES} 个并忽略其余 {dropped} 个账号"
        );
        warning = Some(match warning {
            Some(prev) => format!("{prev}；{msg}"),
            None => msg,
        });
    }

    for p in &mut cfg.profiles {
        p.state.running = false;
        p.config.wave_mode = match p.config.wave_mode.trim().to_ascii_lowercase().as_str() {
            "standard" => "standard".to_string(),
            _ => "optimized".to_string(),
        };
        // Refresh stale past run_time on startup if needed? Python keeps saved run_time in config
        // and uses get_next_run_time() in init_ui (Wait: Python sets self.run_time_edit to get_next_run_time()!).
        // Let's preserve Python's behavior: keep a helper `get_next_run_time` for UI default.
    }
    apply_active_profile(&mut cfg);

    (cfg, warning)
}

fn backup_corrupt(path: &Path) {
    let mut backup_name = path.as_os_str().to_os_string();
    backup_name.push(".corrupt");
    let backup = PathBuf::from(backup_name);
    let _ = fs::rename(path, backup);
}

use std::path::PathBuf;

pub fn load_config() -> (AppConfig, Option<String>) {
    load_config_from(&get_config_path())
}

pub fn save_config_to(path: &Path, cfg: &AppConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| format!("创建配置目录失败: {e}"))?;
        }
    }
    let json_text =
        serde_json::to_string_pretty(cfg).map_err(|e| format!("序列化配置失败: {e}"))?;
    fs::write(path, json_text).map_err(|e| format!("写入配置文件失败: {e}"))
}

pub fn save_config(cfg: &AppConfig) -> Result<(), String> {
    save_config_to(&get_config_path(), cfg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("autoticket_rs_cfg_{tag}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn test_safe_int_variants() {
        assert_eq!(safe_int(None, 0), 0);
        assert_eq!(safe_int(Some(&Value::String(String::new())), 0), 0);
        assert_eq!(safe_int(Some(&Value::String("120".into())), 0), 120);
        assert_eq!(safe_int(Some(&Value::String("120.9".into())), 0), 120);
        assert_eq!(safe_int(Some(&Value::String("bad".into())), -1), -1);
    }

    #[test]
    fn test_mask_display_name() {
        assert_eq!(mask_display_name("石桢楠"), "石**");
        assert_eq!(mask_display_name("  王小明  "), "王**");
        assert_eq!(mask_display_name("Alice"), "A**");
        assert_eq!(mask_display_name("石**"), "石**");
        assert_eq!(mask_display_name(""), "");
        assert_eq!(mask_display_name("   "), "");
    }

    #[test]
    fn test_owner_label_masks_full_name() {
        let mut profile = Profile::new_slot(1);
        profile.auth.display_name = "石桢楠".to_string();
        assert_eq!(profile.owner_label(), "石**");

        profile.auth.display_name.clear();
        profile.auth.login_name = "13800000000".to_string();
        assert_eq!(profile.owner_label(), "1**");

        profile.auth.login_name.clear();
        assert_eq!(profile.owner_label(), "账号1");
    }

    #[test]
    fn test_next_run_time_windows() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        assert_eq!(
            next_run_time_from(NaiveDateTime::new(d, NaiveTime::from_hms_opt(6, 59, 0).unwrap())),
            "2026-12-12 07:00:00"
        );
        assert_eq!(
            next_run_time_from(NaiveDateTime::new(d, NaiveTime::from_hms_opt(9, 0, 0).unwrap())),
            "2026-12-12 11:30:00"
        );
        assert_eq!(
            next_run_time_from(NaiveDateTime::new(d, NaiveTime::from_hms_opt(14, 0, 0).unwrap())),
            "2026-12-12 17:00:00"
        );
        assert_eq!(
            next_run_time_from(NaiveDateTime::new(d, NaiveTime::from_hms_opt(18, 0, 0).unwrap())),
            "2026-12-13 07:00:00"
        );
    }

    #[test]
    fn test_over_limit_profiles_are_truncated_with_warning() {
        let dir = temp_dir("over_limit");
        let cfg_path = dir.join("config.json");

        let mut cfg = AppConfig::default();
        cfg.profiles = (1..=4).map(Profile::new_slot).collect();
        cfg.active_profile_index = 3;
        save_config_to(&cfg_path, &cfg).unwrap();

        let (loaded, warning) = load_config_from(&cfg_path);
        assert_eq!(loaded.profiles.len(), MAX_PROFILES);
        assert!(loaded.active_profile_index < loaded.profiles.len());
        let msg = warning.expect("expected over-limit warning");
        assert!(msg.contains("超过上限"), "unexpected warning: {msg}");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_corrupt_and_legacy_config_handling() {
        let dir = temp_dir("corrupt_legacy");
        let cfg_path = dir.join("config.json");

        fs::write(&cfg_path, "{broken json").unwrap();
        let (cfg1, warn1) = load_config_from(&cfg_path);
        assert!(warn1.is_some());
        assert_eq!(cfg1.profiles.len(), 1);
        assert!(dir.join("config.json.corrupt").exists());

        let legacy = serde_json::json!({
            "login_name": "13800000000",
            "user_id": "u_legacy",
            "ses_id": "ses_legacy",
            "is_logged_in": false,
            "user_name": "测试用户",
            "remain_integral": "36",
            "exchange_id": "11"
        });
        fs::write(&cfg_path, legacy.to_string()).unwrap();
        let (cfg2, warn2) = load_config_from(&cfg_path);
        assert!(warn2.is_none());
        assert_eq!(cfg2.profiles.len(), 1);
        assert_eq!(cfg2.profiles[0].auth.user_id, "u_legacy");
        assert_eq!(cfg2.profiles[0].auth.remain_integral, 36);
        assert_eq!(cfg2.profiles[0].config.exchange_id, "11");
        assert_eq!(cfg2.profiles[0].config.wave_mode, "optimized");
        assert_eq!(cfg2.update_source, "server");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_wave_mode_defaults_and_normalization_for_legacy_config() {
        let dir = temp_dir("wave_mode");
        let cfg_path = dir.join("config.json");

        let legacy_profiles = serde_json::json!({
            "profiles": [{
                "id": "p1",
                "name": "账号1",
                "auth": {},
                "config": {
                    "exchange_id": "10",
                    "run_time": "2027-01-01 07:00:00",
                    "run_count": "10",
                    "time_sleep": "0.2"
                }
            }],
            "active_profile_index": 0
        });
        fs::write(&cfg_path, legacy_profiles.to_string()).unwrap();
        let (cfg, warning) = load_config_from(&cfg_path);
        assert!(warning.is_none());
        assert_eq!(cfg.profiles[0].config.wave_mode, "optimized");
        assert_eq!(cfg.profiles[0].config.time_sleep, "0.2");

        let invalid_profiles = serde_json::json!({
            "profiles": [{
                "id": "p1",
                "name": "账号1",
                "auth": {},
                "config": {
                    "exchange_id": "10",
                    "run_time": "2027-01-01 07:00:00",
                    "run_count": "10",
                    "time_sleep": "0.1",
                    "wave_mode": "invalid-mode"
                }
            }, {
                "id": "p2",
                "name": "账号2",
                "auth": {},
                "config": {
                    "exchange_id": "10",
                    "run_time": "2027-01-01 07:00:00",
                    "run_count": "10",
                    "time_sleep": "0.1",
                    "wave_mode": "STANDARD"
                }
            }],
            "active_profile_index": 0
        });
        fs::write(&cfg_path, invalid_profiles.to_string()).unwrap();
        let (normalized, _) = load_config_from(&cfg_path);
        assert_eq!(normalized.profiles[0].config.wave_mode, "optimized");
        assert_eq!(normalized.profiles[1].config.wave_mode, "standard");

        let default_profile = ProfileConfig::default();
        assert_eq!(default_profile.time_sleep, "0.1");
        assert_eq!(default_profile.wave_mode, "optimized");

        let _ = fs::remove_dir_all(&dir);
    }
}
